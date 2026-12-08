use super::{
    backend::{self, Connection},
    ip,
    state::Controller,
};
use gtk4::{self as gtk, gdk, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::{rc::Rc, time::Duration};

pub struct Ui {
    pub window: gtk::ApplicationWindow,
    status: gtk::Label,
    duration: gtk::Label,
    location: gtk::Label,
    location_flag: gtk::Label,
    public_ip: gtk::Label,
    city_value: gtk::Label,
    country_value: gtk::Label,
    region_value: gtk::Label,
    timezone_value: gtk::Label,
    org_value: gtk::Label,
    verified_value: gtk::Label,
    protocol: gtk::Label,
    error: gtk::Label,
    power: gtk::Button,
    cancel: gtk::Button,
    spinner: gtk::Spinner,
    smart: gtk::Button,
    stack: gtk::Stack,
    list: gtk::Box,
    search: gtk::SearchEntry,
    list_key: std::cell::RefCell<String>,
    card: gtk::ScrolledWindow,
}
pub(super) fn label(text: &str, class: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.add_css_class(class);
    l.set_wrap(true);
    l.set_max_width_chars(44);
    l
}
pub(super) fn button(text: &str, tooltip: &str) -> gtk::Button {
    let b = gtk::Button::with_label(text);
    b.set_tooltip_text(Some(tooltip));
    b
}
pub(super) fn location_button(
    tooltip: &str,
    icon_text: &str,
    icon_class: &str,
    name: &str,
    indicator_text: &str,
    indicator_class: &str,
) -> gtk::Button {
    let select = button("", tooltip);
    select.add_css_class("vpn-location-row");
    select.set_hexpand(true);
    select.set_halign(gtk::Align::Fill);
    let contents = row();
    let icon = label(icon_text, icon_class);
    icon.set_width_request(24);
    let name = label(name, "vpn-list-name");
    name.set_xalign(0.);
    name.set_hexpand(true);
    let indicator = label(indicator_text, indicator_class);
    indicator.set_width_request(18);
    contents.append(&icon);
    contents.append(&name);
    contents.append(&indicator);
    select.set_child(Some(&contents));
    select
}
fn column() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, 12)
}
pub(super) fn row() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, 8)
}
fn info_row(name: &str, value: &gtk::Label) -> gtk::Box {
    let detail = row();
    detail.add_css_class("vpn-detail-row");
    let key = label(name, "vpn-secondary");
    key.set_width_chars(11);
    key.set_xalign(0.);
    value.set_hexpand(true);
    value.set_xalign(1.);
    value.set_single_line_mode(true);
    value.set_ellipsize(gtk::pango::EllipsizeMode::End);
    value.set_max_width_chars(36);
    detail.append(&key);
    detail.append(value);
    detail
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
            .title("ExpressVPN")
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
        let outside = button("", "Close ExpressVPN");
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
        let title = label("ExpressVPN", "vpn-title");
        title.set_hexpand(true);
        title.set_xalign(0.);
        header.append(&shield);
        header.append(&title);
        let stack = gtk::Stack::new();
        stack.set_transition_type(gtk::StackTransitionType::SlideLeftRight);
        stack.set_transition_duration(160);
        let dashboard = column();
        dashboard.set_spacing(10);
        dashboard.append(&header);
        let power = button("󰐥", "Connect or disconnect VPN");
        power.add_css_class("vpn-power");
        power.set_halign(gtk::Align::Center);
        power.set_size_request(104, 104);
        let spinner = gtk::Spinner::new();
        spinner.set_halign(gtk::Align::Center);
        let status = label("Unknown", "vpn-status");
        let cancel = button("Cancel", "Cancel VPN connection");
        cancel.set_visible(false);
        let duration = label("", "vpn-secondary");
        let power_block = column();
        power_block.set_spacing(3);
        power_block.set_halign(gtk::Align::Center);
        power_block.append(&power);
        power_block.append(&spinner);
        power_block.append(&status);
        power_block.append(&cancel);
        power_block.append(&duration);
        dashboard.append(&power_block);
        let server = gtk::Button::new();
        server.add_css_class("vpn-section");
        server.add_css_class("vpn-location-card");
        let server_contents = row();
        let location_flag = label("⚑", "vpn-flag");
        location_flag.set_width_request(28);
        let location_text = column();
        location_text.set_spacing(2);
        location_text.set_hexpand(true);
        location_text.set_halign(gtk::Align::Start);
        location_text.set_valign(gtk::Align::Center);
        let location_heading = label("Location", "vpn-secondary");
        location_heading.set_xalign(0.);
        location_text.append(&location_heading);
        let location = label("Unavailable", "vpn-location");
        location.set_xalign(0.);
        location_text.append(&location);
        let chevron = label("›", "vpn-secondary");
        server_contents.append(&location_flag);
        server_contents.append(&location_text);
        server_contents.append(&chevron);
        server.set_child(Some(&server_contents));
        dashboard.append(&server);
        let info = column();
        info.add_css_class("vpn-section");
        info.set_spacing(4);
        let public_ip = label("Unavailable", "vpn-ip-address");
        public_ip.set_selectable(true);
        let city_value = label("Unavailable", "vpn-detail-value");
        let country_value = label("Unavailable", "vpn-detail-value");
        let region_value = label("Unavailable", "vpn-detail-value");
        let timezone_value = label("Unavailable", "vpn-detail-value");
        let org_value = label("Unavailable", "vpn-detail-value");
        let verified_value = label("Unavailable", "vpn-detail-value");
        let protocol = label("Unavailable", "vpn-detail-value");
        for (name, value) in [
            ("IP Address", &public_ip),
            ("Country", &country_value),
            ("City", &city_value),
            ("Region", &region_value),
            ("Timezone", &timezone_value),
            ("ISP / Org", &org_value),
            ("Verified by", &verified_value),
            ("Protocol", &protocol),
        ] {
            info.append(&info_row(name, value));
        }
        dashboard.append(&info);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&dashboard)
            .max_content_height(640)
            .propagate_natural_height(true)
            .build();
        stack.add_named(&scroll, Some("dashboard"));
        let locations = column();
        locations.set_spacing(8);
        locations.set_vexpand(true);
        let location_header = row();
        let back = button("󰁍", "Back to VPN dashboard");
        back.add_css_class("vpn-icon-button");
        let location_title = label("Change Location", "vpn-title");
        location_title.set_hexpand(true);
        location_title.set_xalign(0.);
        location_header.append(&back);
        location_header.append(&location_title);
        locations.append(&location_header);
        let search = gtk::SearchEntry::new();
        search.set_placeholder_text(Some("Search country or city"));
        search.set_hexpand(true);
        let search_row = row();
        search_row.set_hexpand(true);
        search_row.append(&search);
        let retry = button("󰑐", "Reload locations from ExpressVPN");
        retry.add_css_class("vpn-reload-icon");
        retry.set_size_request(32, 32);
        search_row.append(&retry);
        locations.append(&search_row);
        let list = gtk::Box::new(gtk::Orientation::Vertical, 3);
        list.set_vexpand(true);
        let smart = location_button(
            "Connect to ExpressVPN Smart Location",
            "ϟ",
            "vpn-smart-icon",
            "Smart Location",
            "›",
            "vpn-secondary",
        );
        smart.add_css_class("vpn-smart-location");
        // Reserve the same space as the location rows' favorite button and gap.
        smart.set_margin_end(26 + 8);
        smart.set_visible(false);
        locations.append(&smart);
        let location_scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&list)
            .build();
        locations.append(&location_scroll);
        stack.add_named(&locations, Some("locations"));
        stack.set_visible_child_name("dashboard");
        card.append(&stack);
        let error = label("", "vpn-error");
        error.set_selectable(true);
        card.append(&error);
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
        action(&power, c, |c| {
            if c.can_cancel() {
                c.cancel();
            } else {
                c.operate(None);
            }
        });
        action(&cancel, c, |c| c.cancel());
        action(&server, c, move |c| {
            let stack = c.ui.borrow().as_ref().map(|ui| ui.stack.clone());
            if let Some(stack) = stack {
                stack.set_visible_child_name("locations");
            }
            c.load_regions();
        });
        let s = stack.clone();
        back.connect_clicked(move |_| s.set_visible_child_name("dashboard"));
        action(&smart, c, |c| c.operate(Some("smart".into())));
        action(&retry, c, |c| {
            c.model.borrow_mut().regions.clear();
            c.load_regions();
        });
        let weak = Rc::downgrade(c);
        search.connect_search_changed(move |_| {
            if let Some(c) = weak.upgrade() {
                c.publish();
            }
        });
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
            status,
            duration,
            location,
            location_flag,
            public_ip,
            city_value,
            country_value,
            region_value,
            timezone_value,
            org_value,
            verified_value,
            protocol,
            error,
            power,
            cancel,
            spinner,
            smart,
            stack,
            list,
            search,
            list_key: Default::default(),
            card: card_scroll,
        }
    }
    pub fn render(&self, c: &Controller) {
        self.cancel.set_visible(c.can_cancel());
        let m = c.model.borrow();
        self.status.set_text(m.connection.label());
        for class in ["connected", "disconnected", "connecting", "unknown"] {
            self.power.remove_css_class(class);
        }
        self.power.add_css_class(m.connection.class());
        self.power
            .set_sensitive(c.can_cancel() || (!c.busy.get() && m.connection.operable()));
        self.power.set_tooltip_text(Some(if c.can_cancel() {
            "Cancel VPN connection"
        } else {
            "Connect or disconnect VPN"
        }));
        let transitioning =
            c.busy.get() || (!m.connection.stable() && m.connection != Connection::Unknown);
        self.spinner.set_spinning(transitioning);
        self.spinner.set_visible(transitioning);
        self.duration.set_text(
            &m.observed
                .map(|t| {
                    let n = t.elapsed().as_secs();
                    format!(
                        "Observed session {:02}:{:02}:{:02}",
                        n / 3600,
                        n / 60 % 60,
                        n % 60
                    )
                })
                .unwrap_or_else(|| "Connection start time unavailable".into()),
        );
        self.location.set_text(&if m.region.is_empty() {
            "Unavailable".into()
        } else {
            backend::location(&m.region)
        });
        let protocol = display_protocol(&m.protocol);
        self.protocol.set_text(&protocol);
        self.location_flag.set_text(&ip::region_flag(&m.region));
        if let Some(info) = &m.info {
            self.public_ip.set_text(&info.ip.to_string());
            self.country_value.set_text(
                &info
                    .country
                    .as_deref()
                    .map(ip::country_name)
                    .unwrap_or_else(|| "Unavailable".into()),
            );
            self.city_value.set_text(ip::field(&info.city));
            self.region_value.set_text(ip::field(&info.region));
            self.timezone_value.set_text(ip::field(&info.timezone));
            let org = ip::field(&info.org);
            self.org_value.set_text(org);
            self.org_value.set_tooltip_text(Some(org));
            self.verified_value.set_text("ifconfig.co");
            self.verified_value
                .set_tooltip_text(Some("Public IP details fetched from ifconfig.co"));
        } else {
            self.public_ip.set_text(&m.ip_message);
            self.verified_value.set_text("Unavailable");
            self.verified_value.set_tooltip_text(None);
            for value in [
                &self.country_value,
                &self.city_value,
                &self.region_value,
                &self.timezone_value,
                &self.org_value,
            ] {
                value.set_text("Unavailable");
                value.set_tooltip_text(None);
            }
        }
        self.public_ip.remove_css_class("vpn-ip-connected");
        if m.connection == Connection::Connected {
            self.public_ip.add_css_class("vpn-ip-connected");
        }
        self.smart
            .set_visible(m.regions.iter().any(|id| id == "smart"));
        self.smart
            .set_sensitive(!c.busy.get() && m.connection.operable());
        self.error.set_text(&m.error);
        self.error.set_visible(!m.error.is_empty());
        drop(m);
        super::locations::render(&self.list, &self.search, &self.list_key, c);
    }
    pub fn dashboard(&self) {
        self.stack.set_visible_child_name("dashboard");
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
impl Controller {
    pub fn hide(&self) {
        self.opening.set(false);
        if let Some(ui) = self.ui.borrow().as_ref() {
            ui.window.set_visible(false);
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
                    ui.stack.set_size_request(-1, -1);
                    ui.card.set_margin_bottom(8);
                    ui.card.set_height_request(-1);
                    ui.card.set_max_content_height((height - top - 8).max(160));
                }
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
            this.refresh_ip();
            this.load_regions();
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
