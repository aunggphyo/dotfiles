use super::{
    command::command,
    dashboard::{ProviderView, VpnInfoCard, button, label},
    outline::backend as outline,
    state::VpnManager,
};
use gtk4::{self as gtk, gdk, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::rc::Rc;

pub struct Ui {
    pub window: gtk::ApplicationWindow,
    outline: ProviderView,
    info: VpnInfoCard,
    card: gtk::ScrolledWindow,
}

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
        card.append(&header);
        let outline = ProviderView::new();
        card.append(&outline.widget);
        let error = label("", "vpn-error");
        error.set_visible(false);
        card.append(&error);
        let info = VpnInfoCard::new();
        card.append(&info.widget);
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
        {
            let error = error.clone();
            outline.power.connect_clicked(move |_| match outline::toggle() {
                Ok(()) => error.set_visible(false),
                Err(e) => {
                    error.set_text(&e.to_string());
                    error.set_visible(true);
                }
            });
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
            info,
            outline,
            card: card_scroll,
        }
    }
    pub fn render(&self, c: &VpnManager) {
        let outline = c.outline.borrow();
        crate::vpn::outline::panel::render(&self.outline, &self.info, &outline.0);
        self.info.set_info(
            &c.network.borrow(),
            "Shadowsocks",
            outline.0 == outline::State::Connected,
        );
    }
    fn present(&self, c: &VpnManager) {
        self.render(c);
        self.window.present();
    }
}
impl VpnManager {
    pub fn hide(&self) {
        self.opening.set(false);
        if let Some(ui) = self.ui.borrow().as_ref() {
            ui.window.set_visible(false);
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
                    let output = command("hyprctl", &["-j", name], 3).await?;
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
                let left = (values[1]["x"].as_f64().unwrap_or(monitor_x) - monitor_x - 16.)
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
                let _ = command(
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

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "requires a GTK display; run with the Broadway test display"]
    fn popup_shows_verified_outline_details() {
        use super::*;
        use crate::vpn::network::{Event, Phase};
        gtk::init().unwrap();
        let provider = gtk::CssProvider::new();
        let css_errors = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let recorded = css_errors.clone();
        provider.connect_parsing_error(move |_, section, error| {
            recorded.borrow_mut().push(format!(
                "{}:{}: {error}",
                section.start_location().lines() + 1,
                section.start_location().chars() + 1
            ));
        });
        provider.load_from_data(include_str!("theme.css"));
        assert!(
            css_errors.borrow().is_empty(),
            "CSS errors: {:?}",
            css_errors.borrow()
        );
        install_style();
        let app = gtk::Application::builder()
            .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gtk::gio::Cancellable::NONE).unwrap();
        let c = VpnManager::new(&app);
        {
            let mut network = c.network.borrow_mut();
            network.observe(Event::Vpn(Phase::Down));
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
        ui.render(&c);
        assert_eq!(ui.info.widget, card);
        assert_eq!(labels(0), "Disconnected");
        assert_eq!(labels(1), "192.0.2.1");
        assert_eq!(labels(4), "ifconfig.co");
        assert_eq!(labels(5), "Shadowsocks");
        assert!(c.network.borrow().ticket().is_none());
        c.hide();
        ui.present(&c);
        assert_eq!(c.network.borrow().generation(), version);
        assert!(c.network.borrow().ticket().is_none());

        for (state, expected_status) in [
            (outline::State::Disconnected, "Disconnected"),
            (outline::State::Connecting, "Connecting…"),
            (outline::State::Connected, "Connected"),
            (outline::State::Disconnecting, "Disconnecting…"),
            (outline::State::Error("Sample error".into()), "Needs attention"),
        ] {
            c.outline.borrow_mut().0 = state;
            ui.render(&c);
            assert_eq!(labels(0), expected_status);
        }
    }
}
