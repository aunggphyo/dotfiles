//! Native Rust desktop notification daemon and Waybar/control client.
mod activation;
pub(crate) mod client;
pub mod dbus;
pub mod model;
mod motion;
mod popup;
mod quick;
mod segmented;
pub(crate) mod sound;
mod toasts;
pub(crate) mod trace;
pub mod ui;

use crate::{
    bus,
    common::{Result, fail},
};
use gio::glib::{MainLoop, variant::ToVariant};
use gtk4::prelude::*;
use std::{cell::RefCell, rc::Rc};

pub fn daemon(args: &[String]) -> Result<()> {
    if matches!(args, [flag] if matches!(flag.as_str(), "--help" | "-h")) {
        println!(
            "Usage: arch notifyd\nRun the native Rust notification daemon (org.freedesktop.Notifications)."
        );
        return Ok(());
    }
    if !args.is_empty() {
        return fail("Usage: arch notifyd");
    }

    let app = gtk4::Application::builder()
        .application_id("org.arch.Notify")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    type DaemonHold = Rc<RefCell<Option<(Rc<dbus::Daemon>, gio::ApplicationHoldGuard)>>>;
    let holder: DaemonHold = Rc::new(RefCell::new(None));
    let holder_activate = holder.clone();
    app.connect_activate(move |app| {
        if holder_activate.borrow().is_some() {
            return;
        }
        match dbus::Daemon::start(app) {
            Ok(daemon) => {
                let guard = app.hold();
                *holder_activate.borrow_mut() = Some((daemon, guard));
            }
            Err(err) => {
                eprintln!("arch notifyd: {err}");
                app.quit();
            }
        }
    });
    let empty: [&str; 0] = [];
    let code = app.run_with_args(&empty);
    drop(holder);
    if code != gio::glib::ExitCode::SUCCESS {
        return fail("Notification daemon exited with an error");
    }
    Ok(())
}

pub fn client(args: &[String]) -> Result<()> {
    if matches!(args, [flag] if matches!(flag.as_str(), "--help" | "-h")) {
        println!(
            "Usage: arch notify-client [OPTIONS]
Control the native notification daemon or stream Waybar status.
  --quick-settings        Toggle Quick Settings at the pointer
  --waybar-panel          Toggle the notification center at the Waybar button
  -t, --toggle-panel       Toggle the notification center
  -op, --open-panel        Open the notification center
  -cp, --close-panel       Close the notification center
  -d, --toggle-dnd         Toggle Do Not Disturb
  -C, --close-all          Dismiss all notifications
  -R, --reload-config      Reload notification configuration
  -rs, --reload-css        Reload notification CSS
  -c, --count              Print notification count
  -swb                     Stream Waybar JSON updates"
        );
        return Ok(());
    }
    if args.is_empty() {
        return fail("Specify an option; use arch notify-client --help");
    }

    let mut subscribe_waybar = false;
    let mut methods: Vec<(&str, Option<gio::glib::Variant>)> = Vec::new();
    let mut print_count = false;
    for arg in args {
        match arg.as_str() {
            "-sw" | "--skip-wait" => {}
            "--quick-settings" => {
                let [monitors, cursor, layers] = crate::workflows::runtime::popup_geometry()?;
                let (monitor, top, left, bottom) = crate::waybar::battery::placement_with_size(
                    &monitors, &cursor, &layers, 350.0, 6.0,
                )?;
                methods.push((
                    if bottom {
                        "ToggleQuickSettingsAt"
                    } else {
                        "ToggleQuickSettings"
                    },
                    Some(if bottom {
                        (monitor, top as i32, left as i32, bottom).to_variant()
                    } else {
                        (monitor, top as i32, left as i32).to_variant()
                    }),
                ));
            }
            "--waybar-panel" => {
                let [monitors, cursor, layers] = crate::workflows::runtime::popup_geometry()?;
                let width = model::NotifyConfig::load().control_center_width;
                let (monitor, _, left, bottom) = crate::waybar::battery::placement_with_size(
                    &monitors,
                    &cursor,
                    &layers,
                    width.into(),
                    0.,
                )?;
                methods.push((
                    "ToggleVisibilityAt",
                    Some((monitor, left as i32, bottom).to_variant()),
                ));
            }
            "-t" | "--toggle-panel" => methods.push(("ToggleVisibility", None)),
            "-op" | "--open-panel" => methods.push(("SetVisibility", Some((true,).to_variant()))),
            "-cp" | "--close-panel" => methods.push(("SetVisibility", Some((false,).to_variant()))),
            "-d" | "--toggle-dnd" => methods.push(("ToggleDnd", None)),
            "-C" | "--close-all" => methods.push(("CloseAllNotifications", None)),
            "-R" | "--reload-config" => methods.push(("ReloadConfig", None)),
            "-rs" | "--reload-css" => methods.push(("ReloadCss", None)),
            "-c" | "--count" => print_count = true,
            "-swb" | "--subscribe-waybar" => subscribe_waybar = true,
            other => return fail(format!("Unknown notify-client option: {other}")),
        }
    }

    let conn = bus::connect(gio::BusType::Session)?;
    for (method, arg) in methods {
        let res = bus::call(
            &conn,
            dbus::CTRL_BUS,
            dbus::CTRL_PATH,
            dbus::CTRL_IFACE,
            method,
            arg.as_ref(),
        )?;
        if method == "ToggleDnd"
            && let Some(dnd) = res.child_value(0).get::<bool>()
        {
            println!("{dnd}");
        }
    }
    if print_count {
        let res = bus::call(
            &conn,
            dbus::CTRL_BUS,
            dbus::CTRL_PATH,
            dbus::CTRL_IFACE,
            "NotificationCount",
            None,
        )?;
        let count: u32 = res.child_value(0).get().unwrap_or(0);
        println!("{count}");
    }
    if subscribe_waybar {
        // Share the existing Waybar main loop, including across bar reloads.
        let _tray = activation::tray_host::register(&conn);
        let print_current = |conn: &gio::DBusConnection| {
            if let Ok(res) = bus::call(
                conn,
                dbus::CTRL_BUS,
                dbus::CTRL_PATH,
                dbus::CTRL_IFACE,
                "GetSubscribeData",
                None,
            ) && let Some(json) = res.child_value(0).get::<String>()
            {
                println!("{json}");
            }
        };
        let _sub = conn.subscribe_to_signal(
            Some(dbus::CTRL_BUS),
            Some(dbus::CTRL_IFACE),
            Some("SubscribeData"),
            Some(dbus::CTRL_PATH),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                if let Some(json) = signal.parameters.child_value(0).get::<String>() {
                    println!("{json}");
                }
            },
        );
        let conn_owner = conn.clone();
        let _owner = bus::watch_owners(&conn, move |name| {
            if name == dbus::CTRL_BUS {
                print_current(&conn_owner);
            }
        });
        print_current(&conn);
        MainLoop::new(None, false).run();
    }
    Ok(())
}
