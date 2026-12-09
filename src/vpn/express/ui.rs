use super::{
    backend::{self, Connection},
    state::VpnManager,
};
use crate::vpn::{
    dashboard::{ConnectionView, ProviderView, VpnInfoCard},
    outline::backend as outline,
};
use crate::vpn::{manager::operate_selected, network::Provider};
use gtk4::{self as gtk, gdk, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::{rc::Rc, time::Duration};

pub struct Ui {
    pub window: gtk::ApplicationWindow,
    common: ProviderView,
    outline: ProviderView,
    info: VpnInfoCard,
    error: gtk::Label,
    providers: gtk::Stack,
    card: gtk::ScrolledWindow,
}
pub(super) use crate::vpn::dashboard::{button, label};
fn column() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, 12)
}
pub(super) fn row() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, 8)
}
fn action(b: &gtk::Button, c: &Rc<VpnManager>, f: impl Fn(&Rc<VpnManager>) + 'static) {
    let weak = Rc::downgrade(c);
    b.connect_clicked(move |_| {
        if let Some(c) = weak.upgrade() {
            f(&c);
        }
    });
}
impl Ui {
    pub fn new(c: &Rc<VpnManager>) -> Self {
        let window = gtk::ApplicationWindow::builder()
            .application(&c.app)
            .title("VPN")
            .decorated(false)
            .build();
        window.init_layer_shell();
        window.set_namespace(Some("dotfiles-vpn"));
        window.set_layer(Layer::Overlay);
        window.set_exclusive_zone(-1);
        for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            window.set_anchor(edge, true);
        }
        // Let the desktop authentication agent take keyboard focus.
        window.set_keyboard_mode(KeyboardMode::OnDemand);
        Self::contents(c, window)
    }
    fn contents(c: &Rc<VpnManager>, window: gtk::ApplicationWindow) -> Self {
        window.add_css_class("vpn-window");
        let overlay = gtk::Overlay::new();
        let outside = button("", "Close VPN");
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
        let title = label("VPN", "vpn-title");
        title.set_wrap(false);
        title.set_hexpand(true);
        title.set_xalign(0.);
        header.append(&shield);
        header.append(&title);
        let common = ProviderView::new();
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
        let outline = ProviderView::new();
        let providers = gtk::Stack::new();
        providers.set_vhomogeneous(false);
        providers.add_titled(&outline.widget, Some("outline"), "Outline");
        providers.add_titled(&express_page, Some("express"), "ExpressVPN");
        let tabs = gtk::StackSwitcher::new();
        tabs.set_stack(Some(&providers));
        tabs.add_css_class("vpn-provider-tabs");
        tabs.set_valign(gtk::Align::Center);
        header.append(&tabs);
        card.append(&providers);
        let info = VpnInfoCard::new();
        card.append(&info.widget);
        let weak = Rc::downgrade(c);
        providers.connect_visible_child_name_notify(move |_| {
            if let Some(c) = weak.upgrade()
                && let Some(ui) = c.ui.borrow().as_ref()
            {
                ui.render(&c);
            }
        });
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
        for dashboard in [&common, &outline] {
            for (button, cancel) in [(&dashboard.power, false), (&dashboard.cancel, true)] {
                let weak = Rc::downgrade(c);
                let providers = providers.clone();
                button.connect_clicked(move |button| {
                    if let Some(c) = weak.upgrade() {
                        let provider =
                            if providers.visible_child_name().as_deref() == Some("express") {
                                Provider::Express
                            } else {
                                Provider::Outline
                            };
                        let weak = button.downgrade();
                        operate_selected(&c, provider, cancel, move |msg| {
                            if let Some(button) = weak.upgrade() {
                                button.set_tooltip_text(Some(msg));
                            }
                        });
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
            info,
            outline,
            error,
            providers,
            card: card_scroll,
        }
    }
    pub fn render(&self, c: &VpnManager) {
        let outline = c.outline.borrow();
        crate::vpn::outline::panel::render(&self.outline, &outline.0, outline.1);
        let m = c.model.borrow();
        let (protocol, connected) =
            if self.providers.visible_child_name().as_deref() == Some("express") {
                (
                    display_protocol(&m.protocol),
                    m.connection == Connection::Connected,
                )
            } else {
                ("Shadowsocks".into(), outline.0 == outline::State::Connected)
            };
        let network = c.network.borrow();
        self.info.set_info(&network, &protocol, connected);
        if c.switching.get() {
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
            self.outline.set_connection(status);
            return;
        }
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
        self.error.set_text(&m.error);
        self.error.set_visible(!m.error.is_empty());
        drop(m);
    }
    fn present(&self, c: &VpnManager) {
        self.providers.set_visible_child_name("outline");
        self.render(c);
        self.window.present();
    }
    fn duration_tick(&self, c: &VpnManager) {
        self.common
            .set_elapsed(c.model.borrow().observed.map(|t| t.elapsed()));
        self.outline
            .set_elapsed(c.outline.borrow().1.and_then(|t| t.elapsed().ok()));
    }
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
impl VpnManager {
    pub fn hide(&self) {
        self.opening.set(false);
        if let Some(ui) = self.ui.borrow().as_ref() {
            ui.window.set_visible(false);
            ui.providers.set_visible_child_name("outline");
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
                ui.present(&this);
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
pub fn tick(c: &Rc<VpnManager>) {
    let weak = Rc::downgrade(c);
    glib::timeout_add_local(Duration::from_secs(1), move || {
        let Some(c) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        if let Some(ui) = c.ui.borrow().as_ref()
            && ui.window.is_visible()
        {
            ui.duration_tick(&c);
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
    #[test]
    #[ignore = "requires a GTK display; run with the Broadway test display"]
    fn popup_tabs_and_ticks_share_one_verified_card_without_dispatch() {
        use super::*;
        use crate::vpn::network::{Event, Phase, Provider};
        gtk::init().unwrap();
        let app = gtk::Application::builder()
            .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gtk::gio::Cancellable::NONE).unwrap();
        let c = VpnManager::new(&app);
        {
            let mut network = c.network.borrow_mut();
            network.observe(Event::Vpn(Provider::Express, Phase::Down));
            network.observe(Event::Startup);
            let ticket = network.ticket().unwrap();
            network.begin(ticket).unwrap();
            network.finish(
                ticket,
                Ok(serde_json::from_str(r#"{"ip":"192.0.2.1"}"#).unwrap()),
            );
        }
        let window = gtk::ApplicationWindow::builder().application(&app).build();
        c.ui.replace(Some(Ui::contents(&c, window)));
        let ui = c.ui.borrow();
        let ui = ui.as_ref().unwrap();
        let card = ui.info.widget.clone();
        let labels = |index: usize| {
            let mut row = card.first_child().unwrap();
            for _ in 0..index {
                row = row.next_sibling().unwrap();
            }
            row.last_child()
                .unwrap()
                .downcast::<gtk::Label>()
                .unwrap()
                .text()
                .to_string()
        };
        let version = c.network.borrow().generation();
        ui.present(&c);
        for (tab, protocol) in [("express", "Unavailable"), ("outline", "Shadowsocks")] {
            ui.providers.set_visible_child_name(tab);
            ui.render(&c);
            ui.duration_tick(&c);
            assert_eq!(ui.info.widget, card);
            assert_eq!(labels(0), "192.0.2.1");
            assert_eq!(labels(3), "ifconfig.co");
            assert_eq!(labels(4), protocol);
            assert!(c.network.borrow().ticket().is_none());
        }
        c.hide();
        ui.present(&c);
        assert_eq!(c.network.borrow().generation(), version);
        assert!(c.network.borrow().ticket().is_none());
    }
}
