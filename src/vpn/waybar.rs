use super::{
    express::status_path,
    outline::backend::{self, State},
};
use crate::common::Result;
use gtk4::{gio, glib, prelude::*};
use std::{
    fs,
    io::{self, Write},
    process::{Command, Stdio},
    rc::Rc,
};

pub fn run() -> Result<()> {
    let context = glib::MainContext::default();
    let _owner = context.acquire()?;
    let path = status_path()?;
    let directory = path.parent().unwrap().to_owned();
    let emit = Rc::new(move || {
        let express = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
        let express_class = express
            .as_ref()
            .and_then(|v| v["class"].as_str())
            .unwrap_or("unknown");
        let outline = backend::status().unwrap_or_else(|e| State::Error(e.to_string()));
        let class = match &outline {
            State::Connecting | State::Disconnecting => "connecting",
            State::Connected => "connected",
            State::Error(_) if express_class != "connected" => "error",
            _ => express_class,
        };
        let tooltip = format!(
            "VPN Control\nOutline: {}\nExpressVPN: {}",
            outline.label(),
            express_class
        );
        let message =
            serde_json::json!({"text":"󰒃 VPN","class":class,"tooltip":tooltip}).to_string();
        let mut out = io::stdout().lock();
        if writeln!(out, "{}", message.trim())
            .and_then(|_| out.flush())
            .is_err()
        {
            std::process::exit(0);
        }
    });
    let monitor = gio::File::for_path(directory)
        .monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)?;
    // Print the last known state immediately, then keep stdout synchronized
    // even if the filesystem monitor misses an atomic-replace notification.
    emit();
    let emit_periodic = emit.clone();
    glib::timeout_add_local(std::time::Duration::from_secs(3), move || {
        emit_periodic();
        glib::ControlFlow::Continue
    });
    let emit_changed = emit.clone();
    monitor.connect_changed(move |_, file, other, _| {
        if file
            .basename()
            .is_some_and(|p| p == std::path::Path::new("waybar.json"))
            || other
                .and_then(|p| p.basename())
                .is_some_and(|p| p == std::path::Path::new("waybar.json"))
        {
            emit_changed();
        }
    });
    let mut child = Command::new(std::env::current_exe()?)
        .args(["--vpn", "service"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // A remote invocation exits immediately; reap it without blocking GLib.
    glib::timeout_add_local(std::time::Duration::from_secs(1), move || {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => glib::ControlFlow::Break,
            Ok(None) => glib::ControlFlow::Continue,
        }
    });
    let main_loop = glib::MainLoop::new(Some(&context), false);
    let seen = Rc::new(std::cell::Cell::new(false));
    let arrived = seen.clone();
    let departed = seen.clone();
    let ended = main_loop.clone();
    let watcher = gio::bus_watch_name(
        gio::BusType::Session,
        "io.github.aunggphyo.Dotfiles.Vpn",
        gio::BusNameWatcherFlags::NONE,
        move |_, _, _| {
            arrived.set(true);
        },
        move |_, _| {
            if departed.get() {
                ended.quit();
            }
        },
    );
    let ended = main_loop.clone();
    glib::timeout_add_local_once(std::time::Duration::from_secs(10), move || {
        if !seen.get() {
            ended.quit();
        }
    });
    main_loop.run();
    gio::bus_unwatch_name(watcher);
    Ok(())
}
