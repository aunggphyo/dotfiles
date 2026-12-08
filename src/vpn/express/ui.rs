use super::{
    backend::{self, Connection},
    state::Controller,
};
use crate::vpn::{
    dashboard::{ConnectionView, Dashboard},
    outline::backend as outline,
};
use gtk4::{self as gtk, gdk, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::{cell::Cell, rc::Rc, time::Duration};

pub struct Ui {
    pub window: gtk::ApplicationWindow,
    common: Dashboard,
    outline: Rc<crate::vpn::outline::panel::Panel>,
    error: gtk::Label,
    providers: gtk::Stack,
    card: gtk::ScrolledWindow,
    switching: Rc<Cell<bool>>,
}
pub(super) use crate::vpn::dashboard::{button, label};
fn column() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, 12)
}
pub(super) fn row() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, 8)
}
fn action(b: &gtk::Button, c: &Rc<Controller>, f: impl Fn(&Rc<Controller>) + 'static) {
    let weak = Rc::downgrade(c);
    b.connect_clicked(move |_| {
        if let Some(c) = weak.upgrade() {
            f(&c);
        }
    });
}
impl Ui {
    pub fn new(c: &Rc<Controller>) -> Self {
        let window = gtk::ApplicationWindow::builder()
            .application(&c.app)
            .title("VPN Control")
            .decorated(false)
            .build();
        window.init_layer_shell();
        window.set_namespace(Some("dotfiles-vpn"));
        window.set_layer(Layer::Overlay);
        window.set_keyboard_mode(KeyboardMode::Exclusive);
        window.set_exclusive_zone(-1);
        for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            window.set_anchor(edge, true);
        }
        window.add_css_class("vpn-window");
        let overlay = gtk::Overlay::new();
        let outside = button("", "Close VPN Control");
        outside.add_css_class("vpn-outside");
        outside.set_hexpand(true);
        outside.set_vexpand(true);
        overlay.set_child(Some(&outside));
        let card = column();
        card.add_css_class("vpn-card");
        // 366px content + 24px padding + 2px border ~= 392px.
        card.set_width_request(366);
        card.set_halign(gtk::Align::Start);
        card.set_valign(gtk::Align::Start);

        let header = row();
        let shield = label("󰒃", "vpn-shield");
        let title = label("VPN Control", "vpn-title");
        title.set_wrap(false);
        title.set_hexpand(true);
        title.set_xalign(0.);
        header.append(&shield);
        header.append(&title);
        let common = Dashboard::new();
        card.append(&header);
        let express = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&common.widget)
            .max_content_height(640)
            .propagate_natural_height(true)
            .build();
        let express_page = column();
        let error = label("", "vpn-error");
        error.set_selectable(true);
        express_page.append(&express);
        express_page.append(&error);
        let outline = crate::vpn::outline::panel::Panel::new();
        let providers = gtk::Stack::new();
        providers.set_vhomogeneous(false);
        providers.add_titled(&outline.dashboard.widget, Some("outline"), "Outline");
        providers.add_titled(&express_page, Some("express"), "ExpressVPN");
        let tabs = gtk::StackSwitcher::new();
        tabs.set_stack(Some(&providers));
        tabs.add_css_class("vpn-provider-tabs");
        tabs.set_valign(gtk::Align::Center);
        header.append(&tabs);
        // Let the desktop authentication agent take keyboard focus.
        window.set_keyboard_mode(KeyboardMode::OnDemand);
        card.append(&providers);
        let switching = Rc::new(Cell::new(false));
        let card_scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&card)
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .build();
        card_scroll.set_margin_top(46);
        card_scroll.set_margin_end(8);
        card_scroll.set_max_content_height(680);
        overlay.add_overlay(&card_scroll);
        window.set_child(Some(&overlay));
        action(&outside, c, |c| c.hide());
        for dashboard in [&common, &outline.dashboard] {
            for (button, cancel) in [(&dashboard.power, false), (&dashboard.cancel, true)] {
                let weak = Rc::downgrade(c);
                let providers = providers.clone();
                let switching = switching.clone();
                button.connect_clicked(move |button| {
                    if let Some(c) = weak.upgrade() {
                        operate_selected(&c, &providers, &switching, cancel, button);
                    }
                });
            }
        }
        let key = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(c);
        key.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                if let Some(c) = weak.upgrade() {
                    c.hide();
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        window.add_controller(key);
        let weak = Rc::downgrade(c);
        window.connect_close_request(move |_| {
            if let Some(c) = weak.upgrade() {
                c.hide();
            }
            glib::Propagation::Stop
        });
        Self {
            window,
            common,
            outline,
            error,
            providers,
            card: card_scroll,
            switching,
        }
    }
    pub fn render(&self, c: &Controller) {
        self.outline.refresh();
        if self.switching.get() {
            let status = ConnectionView {
                status: "Switching VPN",
                class: "connecting",
                action: "Waiting for the selected VPN provider",
                enabled: false,
                transitioning: true,
                cancellable: false,
                elapsed: None,
            };
            self.common.set_connection(status);
            self.outline.dashboard.set_connection(status);
            return;
        }
        let m = c.model.borrow();
        let cancellable = c.can_cancel();
        self.common.set_connection(ConnectionView {
            status: m.connection.label(),
            class: m.connection.class(),
            action: if cancellable {
                "Cancel ExpressVPN connection"
            } else if m.connection == Connection::Connected {
                "Disconnect ExpressVPN"
            } else {
                "Connect ExpressVPN"
            },
            enabled: cancellable || (!c.busy.get() && m.connection.operable()),
            transitioning: c.busy.get()
                || (!m.connection.stable() && m.connection != Connection::Unknown),
            cancellable,
            elapsed: m.observed.map(|t| t.elapsed()),
        });
        self.common.set_info(
            m.info.as_ref(),
            &m.ip_message,
            &display_protocol(&m.protocol),
            m.connection == Connection::Connected,
        );
        self.error.set_text(&m.error);
        self.error.set_visible(!m.error.is_empty());
        drop(m);
    }
    pub fn dashboard(&self) {}
}
fn display_protocol(protocol: &str) -> String {
    match protocol.to_ascii_lowercase().as_str() {
        "lightwayudp" => "Lightway UDP".into(),
        "lightwaytcp" => "Lightway TCP".into(),
        "openvpnudp" => "OpenVPN UDP".into(),
        "openvpntcp" => "OpenVPN TCP".into(),
        "wireguard" => "WireGuard".into(),
        "auto" => "Automatic".into(),
        "" => "Unavailable".into(),
        _ => protocol.into(),
    }
}
fn operate_selected(
    c: &Rc<Controller>,
    providers: &gtk::Stack,
    switching: &Rc<Cell<bool>>,
    cancel: bool,
    button: &gtk::Button,
) {
    if switching.get() {
        return;
    }
    let selected = providers
        .visible_child_name()
        .unwrap_or_else(|| "outline".into());
    let state = outline::status().unwrap_or_else(|e| outline::State::Error(e.to_string()));
    let express = c.model.borrow().connection;
    if selected == "outline" {
        match &state {
            outline::State::Connecting => {
                if let Err(e) = outline::cancel() {
                    button.set_tooltip_text(Some(&e.to_string()));
                }
                return;
            }
            outline::State::Disconnecting => return,
            outline::State::Connected if !cancel => {
                if let Err(e) = outline::disconnect() {
                    button.set_tooltip_text(Some(&e.to_string()));
                }
                return;
            }
            outline::State::Connected => return,
            outline::State::Disconnected | outline::State::Error(_) => {}
        }
        if cancel {
            return;
        }
        if express != Connection::Disconnected {
            switch_provider(
                c.clone(),
                switching.clone(),
                button.downgrade(),
                Provider::Outline,
            );
        } else if let Err(e) = if matches!(state, outline::State::Error(_)) {
            outline::toggle()
        } else {
            outline::connect()
        } {
            button.set_tooltip_text(Some(&e.to_string()));
        }
    } else {
        if c.can_cancel() {
            c.cancel();
            return;
        }
        if matches!(
            express,
            Connection::Disconnecting | Connection::Reconnecting | Connection::Connecting
        ) {
            return;
        }
        if matches!(express, Connection::Connected | Connection::Interrupted) {
            if !cancel {
                c.operate(None);
            }
            return;
        }
        if cancel || express != Connection::Disconnected {
            return;
        }
        if state != outline::State::Disconnected {
            switch_provider(
                c.clone(),
                switching.clone(),
                button.downgrade(),
                Provider::Express,
            );
        } else {
            c.operate(None);
        }
    }
}

#[derive(Clone, Copy)]
enum Provider {
    Outline,
    Express,
}

fn switch_provider(
    c: Rc<Controller>,
    switching: Rc<Cell<bool>>,
    button: glib::WeakRef<gtk::Button>,
    target: Provider,
) {
    if switching.replace(true) {
        return;
    }
    glib::MainContext::default().spawn_local(async move {
        let result = async {
            if c.model.borrow().connection == Connection::Unknown {
                c.refresh();
                wait_until(|| c.model.borrow().connection != Connection::Unknown).await?;
            }
            match target {
                Provider::Outline => {
                    match outline::status().map_err(|e| e.to_string())? {
                        outline::State::Connecting => {
                            outline::cancel().map_err(|e| e.to_string())?
                        }
                        outline::State::Connected | outline::State::Error(_) => {
                            outline::disconnect().map_err(|e| e.to_string())?
                        }
                        outline::State::Disconnecting | outline::State::Disconnected => {}
                    }
                    wait_until(|| {
                        outline::status().is_ok_and(|s| s == outline::State::Disconnected)
                    })
                    .await?;
                    if c.can_cancel() {
                        c.cancel();
                    } else if c.model.borrow().connection != Connection::Disconnected {
                        c.operate(None);
                    }
                    wait_until(|| {
                        c.model.borrow().connection == Connection::Disconnected && !c.busy.get()
                    })
                    .await?;
                    outline::connect().map_err(|e| e.to_string())
                }
                Provider::Express => {
                    let state = c.model.borrow().connection;
                    if c.can_cancel() {
                        c.cancel();
                    } else if state != Connection::Disconnected {
                        c.operate(None);
                    }
                    wait_until(|| {
                        c.model.borrow().connection == Connection::Disconnected && !c.busy.get()
                    })
                    .await?;
                    match outline::status().map_err(|e| e.to_string())? {
                        outline::State::Connecting => {
                            outline::cancel().map_err(|e| e.to_string())?
                        }
                        outline::State::Connected | outline::State::Error(_) => {
                            outline::disconnect().map_err(|e| e.to_string())?
                        }
                        outline::State::Disconnecting | outline::State::Disconnected => {}
                    }
                    wait_until(|| {
                        outline::status().is_ok_and(|s| s == outline::State::Disconnected)
                    })
                    .await?;
                    c.operate(None);
                    Ok(())
                }
            }
        }
        .await;
        if let Err(error) = result {
            if let Some(button) = button.upgrade() {
                button.set_tooltip_text(Some(&error));
            }
        }
        switching.set(false);
        if let Some(ui) = c.ui.borrow().as_ref() {
            ui.render(&c);
        }
    });
}

async fn wait_until(mut ready: impl FnMut() -> bool) -> Result<(), String> {
    for _ in 0..450 {
        if ready() {
            return Ok(());
        }
        glib::timeout_future(Duration::from_millis(200)).await;
    }
    Err(
        "Timed out waiting for the other VPN to disconnect; the selected VPN was not started."
            .into(),
    )
}

impl Controller {
    pub fn hide(&self) {
        self.opening.set(false);
        if let Some(ui) = self.ui.borrow().as_ref() {
            ui.window.set_visible(false);
            ui.providers.set_visible_child_name("outline");
            ui.dashboard();
            ui.card.vadjustment().set_value(0.0);
        }
    }
    pub fn show(self: &Rc<Self>) {
        self.opening.set(true);
        let this = self.clone();
        glib::MainContext::default().spawn_local(async move {
            // Match the calendar's top-bar geometry and monitor-under-pointer convention.
            let geometry = async {
                let mut values = Vec::new();
                for name in ["monitors", "cursorpos", "layers"] {
                    let output = backend::command("hyprctl", &["-j", name], 3).await?;
                    values.push(
                        serde_json::from_str::<serde_json::Value>(&output)
                            .map_err(|e| e.to_string())?,
                    );
                }
                let (name, top) = crate::calendar::placement(&values[0], &values[1], &values[2])
                    .map_err(|e| e.to_string())?;
                let monitor = values[0]
                    .as_array()
                    .and_then(|ms| ms.iter().find(|m| m["name"] == name))
                    .ok_or("Monitor missing")?;
                let scale = monitor["scale"].as_f64().unwrap_or(1.);
                let rotated = monitor["transform"].as_i64().unwrap_or(0) % 2 != 0;
                let monitor_x = monitor["x"].as_f64().unwrap_or(0.);
                let monitor_width = monitor[if rotated { "height" } else { "width" }]
                    .as_f64()
                    .unwrap_or(1920.)
                    / scale;
                let height = monitor[if rotated { "width" } else { "height" }]
                    .as_f64()
                    .unwrap_or(1080.)
                    / scale;
                let module_text = super::status_path()
                    .ok()
                    .and_then(|path| std::fs::read_to_string(path).ok())
                    .and_then(|json| serde_json::from_str::<serde_json::Value>(&json).ok())
                    .and_then(|json| json["text"].as_str().map(str::to_owned))
                    .unwrap_or_default();
                let module_width =
                    (module_text.chars().count() as f64 * 8.4 + 20.).clamp(80., 220.);
                // Waybar doesn't expose per-module geometry. The click position
                // and rendered label width approximate the button's start edge;
                // clamp the popup so its full card stays on the selected monitor.
                let left =
                    (values[1]["x"].as_f64().unwrap_or(monitor_x) - monitor_x - module_width / 2.)
                        .round()
                        .clamp(8., (monitor_width - 400.).max(8.)) as i32;
                Ok::<_, String>((name, top as i32, left, height as i32))
            }
            .await;
            if !this.opening.get() {
                return;
            }
            if this.ui.borrow().is_none() {
                this.ui.replace(Some(Ui::new(&this)));
            }
            if let Some(ui) = this.ui.borrow().as_ref() {
                if let Ok((name, top, left, height)) = geometry {
                    if let Some(display) = gdk::Display::default() {
                        for object in display.monitors().iter::<gdk::Monitor>().flatten() {
                            if object.connector().as_deref() == Some(&name) {
                                ui.window.set_monitor(Some(&object));
                                break;
                            }
                        }
                    }
                    ui.card.set_margin_top(top);
                    ui.card.set_margin_start(left);
                    ui.card.set_margin_end(0);
                    // Bound the whole card on small/scaled screens.
                    ui.providers.set_size_request(-1, -1);
                    ui.card.set_margin_bottom(8);
                    ui.card.set_height_request(-1);
                    ui.card.set_max_content_height((height - top - 8).max(160));
                }
                ui.providers.set_visible_child_name("outline");
                ui.dashboard();
                ui.window.present();
            }
            // Existing popups expose close IPC; no global popup broker exists.
            let shell = std::env::var_os("XDG_CONFIG_HOME")
                .map(std::path::PathBuf::from)
                .or_else(|| crate::common::home().ok().map(|p| p.join(".config")));
            if let Some(config) = shell {
                let path = config.join("quickshell/waybar-calendar");
                let _ = backend::command(
                    "quickshell",
                    &[
                        "-p",
                        &path.to_string_lossy(),
                        "ipc",
                        "call",
                        "calendar",
                        "close",
                    ],
                    2,
                )
                .await;
            }
            this.publish();
            this.refresh();
        });
    }
}
pub fn install_style() {
    if let Some(display) = gdk::Display::default() {
        let provider = gtk::CssProvider::new();
        provider.load_from_data(include_str!("theme.css"));
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}
pub fn tick(c: &Rc<Controller>) {
    let weak = Rc::downgrade(c);
    glib::timeout_add_local(Duration::from_secs(1), move || {
        let Some(c) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        if let Some(ui) = c.ui.borrow().as_ref()
            && ui.window.is_visible()
        {
            ui.render(&c);
        }
        glib::ControlFlow::Continue
    });
}

#[cfg(test)]
mod tests {
    use super::Connection;

    #[test]
    fn provider_states_are_distinct() {
        assert_ne!(Connection::Connected, Connection::Disconnected);
        assert_ne!(Connection::Connecting, Connection::Disconnecting);
    }
}
