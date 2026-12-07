mod backend;
mod config;
mod ip;
mod locations;
mod state;
mod ui;
mod waybar;

use crate::common::{Result, fail};
use gtk4::{gio, glib, prelude::*};
use std::{cell::RefCell, fs, path::PathBuf, rc::Rc};

pub fn status_path() -> Result<PathBuf> {
    Ok(state::runtime()?.join("waybar.json"))
}
pub fn operation_lock() -> Result<fs::File> {
    let file = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(state::runtime()?.join("operation.lock"))?;
    file.try_lock()
        .map_err(|_| "Another VPN operation is running")?;
    Ok(file)
}
pub fn main(args: &[String]) -> Result<()> {
    let action = match args {
        [] => "popup",
        [action]
            if ["popup", "toggle", "close", "service", "waybar"].contains(&action.as_str()) =>
        {
            action
        }
        _ => return fail("Usage: --vpn [popup|toggle|close|service|waybar]"),
    };
    if action == "waybar" {
        return waybar::run();
    }
    // GApplication forwards commands to the existing per-session instance via
    // the session bus, including when two bars are clicked simultaneously.
    let app = gtk4::Application::builder()
        .application_id("io.github.aunggphyo.Dotfiles.Vpn")
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    let controller: Rc<RefCell<Option<Rc<state::Controller>>>> = Default::default();
    let slot = controller.clone();
    app.connect_startup(move |app| {
        ui::install_style();
        // Keep monitoring while the popup is closed; no hidden tiled window.
        let guard = app.hold();
        app.connect_shutdown(move |_| {
            let _ = &guard;
        });
        let c = state::Controller::new(app);
        for (name, handler) in [("connect", true), ("favorite", false)] {
            let action = gio::SimpleAction::new(name, Some(&String::static_variant_type()));
            let weak = Rc::downgrade(&c);
            action.connect_activate(move |_, parameter| {
                let Some(c) = weak.upgrade() else {
                    return;
                };
                let Some(id) = parameter.and_then(|p| p.get::<String>()) else {
                    return;
                };
                if !c.model.borrow().regions.contains(&id) {
                    return;
                }
                if handler {
                    c.operate(Some(id));
                    if let Some(ui) = c.ui.borrow().as_ref() {
                        ui.dashboard();
                    }
                } else {
                    c.favorite(&id);
                }
            });
            app.add_action(&action);
        }
        for signal in [2, 15] {
            let app = app.clone();
            glib::unix_signal_add_local(signal, move || {
                app.quit();
                glib::ControlFlow::Break
            });
        }
        c.refresh();
        for kind in ["connectionstate", "region", "protocol"] {
            c.monitor(kind);
        }
        let weak = Rc::downgrade(&c);
        glib::timeout_add_local(std::time::Duration::from_secs(5), move || {
            if let Some(c) = weak.upgrade() {
                c.poll_status();
                glib::ControlFlow::Continue
            } else {
                glib::ControlFlow::Break
            }
        });
        ui::tick(&c);
        slot.replace(Some(c));
    });
    let slot = controller.clone();
    app.connect_command_line(move |_, command| {
        let Some(c) = slot.borrow().as_ref().cloned() else {
            return glib::ExitCode::FAILURE;
        };
        let args = command.arguments();
        match args.get(1).and_then(|a| a.to_str()).unwrap_or("popup") {
            "popup" => {
                let visible = c.opening.get()
                    || c.ui
                        .borrow()
                        .as_ref()
                        .is_some_and(|ui| ui.window.is_visible());
                if visible {
                    c.hide();
                } else {
                    c.show();
                }
            }
            "close" => c.hide(),
            "toggle" => {
                if c.model.borrow().connection.operable() {
                    c.operate(None);
                } else if c.model.borrow().connection == backend::Connection::Unknown
                    && !c.busy.get()
                {
                    c.pending_toggle.set(true);
                    c.refresh();
                }
            }
            _ => {}
        }
        glib::ExitCode::SUCCESS
    });
    app.connect_shutdown(move |_| {
        if let Some(c) = controller.borrow().as_ref() {
            c.stop();
        }
    });
    let code = app.run_with_args(&["dotfiles-vpn", action]);
    if code != glib::ExitCode::SUCCESS {
        return fail("VPN service failed; requires Wayland and a session D-Bus");
    }
    Ok(())
}
