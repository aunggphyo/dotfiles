pub(super) mod backend;
pub(super) mod panel;
use crate::common::{Result, fail};
use backend::State;
use gio::{glib, prelude::*};
use std::{
    cell::RefCell,
    io::{self, Write},
    rc::Rc,
    time::Duration,
};

fn render() -> String {
    let state = backend::status().unwrap_or_else(|e| State::Error(e.to_string()));
    let (icon, class, tip) = match &state {
        State::Disconnected => (
            "󰦞",
            "disconnected",
            "Outline disconnected · Click for controls",
        ),
        State::Connecting => ("󰔟", "connecting", "Outline connecting · Click for controls"),
        State::Connected => ("󰒃", "connected", "Outline connected · Click for controls"),
        State::Disconnecting => ("󰔟", "disconnecting", "Outline cleaning up · Please wait"),
        State::Error(message) => ("󰀦", "error", message.as_str()),
    };
    serde_json::json!({"text":icon,"class":class,"tooltip":tip}).to_string()
}

fn waybar() -> Result<()> {
    let previous = RefCell::new(String::new());
    let emit = Rc::new(move || {
        let line = render();
        if line == *previous.borrow() {
            return;
        }
        let mut stdout = io::stdout().lock();
        if writeln!(stdout, "{line}")
            .and_then(|_| stdout.flush())
            .is_err()
        {
            std::process::exit(0);
        }
        previous.replace(line);
    });
    let monitor = gio::File::for_path(backend::runtime()?)
        .monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)?;
    let changed = emit.clone();
    monitor.connect_changed(move |_, file, other, _| {
        if [Some(file), other].into_iter().flatten().any(|f| {
            f.basename()
                .is_some_and(|p| p == std::path::Path::new("state"))
        }) {
            changed();
        }
    });
    emit();
    glib::timeout_add_local(Duration::from_secs(3), move || {
        emit();
        glib::ControlFlow::Continue
    });
    glib::MainLoop::new(None, false).run();
    Ok(())
}

pub fn main(args: &[String]) -> Result<()> {
    match args {
        [a] if a == "popup" || a == "close" => super::popup::run(a),
        [a] if a == "waybar" => waybar(),
        [a] if a == "status" => {
            println!("{}", render());
            Ok(())
        }
        [a] if a == "toggle" => backend::toggle(),
        [a] if a == "connect" => backend::connect(),
        [a] if a == "disconnect" => backend::disconnect(),
        [a] if a == "cancel" => backend::cancel(),
        [a, b] if a == "worker" && matches!(b.as_str(), "up" | "down") => {
            backend::worker(b == "down")
        }
        _ => fail("Usage: --outline popup|close|waybar|status|toggle|connect|cancel|disconnect"),
    }
}
