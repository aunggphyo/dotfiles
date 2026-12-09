use super::{network::Event, network_monitor::NetworkMonitor, state, ui};
use crate::common::{Result, fail};
use gtk4::{gio, glib, prelude::*};
use std::{cell::RefCell, rc::Rc};

pub fn run(action: &str) -> Result<()> {
    // GApplication forwards commands to the existing per-session instance via
    // the session bus, including when two bars are clicked simultaneously.
    let app = gtk4::Application::builder()
        .application_id("io.github.aunggphyo.Dotfiles.Outline")
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    let controller: Rc<RefCell<Option<Rc<state::VpnManager>>>> = Default::default();
    let slot = controller.clone();
    app.connect_startup(move |app| {
        ui::install_style();
        // Keep monitoring while the popup is closed; no hidden tiled window.
        let guard = app.hold();
        app.connect_shutdown(move |_| {
            let _ = &guard;
        });
        let c = state::VpnManager::new(app);
        for signal in [2, 15] {
            let app = app.clone();
            glib::unix_signal_add_local(signal, move || {
                app.quit();
                glib::ControlFlow::Break
            });
        }
        c.network_monitor.replace(Some(NetworkMonitor::start(&c)));
        c.network_event(Event::Startup);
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
            _ => {}
        }
        glib::ExitCode::SUCCESS
    });
    let code = app.run_with_args(&["dotfiles-vpn", action]);
    if code != glib::ExitCode::SUCCESS {
        return fail("VPN service failed; requires Wayland and a session D-Bus");
    }
    Ok(())
}
