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
    protocol: gtk::Label,
    error: gtk::Label,
    power: gtk::Button,
    spinner: gtk::Spinner,
    copy: gtk::Button,
    refresh: gtk::Button,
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
        // 366px content + 32px horizontal padding + 2px border ~= 400px.
        card.set_width_request(366);
        card.set_halign(gtk::Align::End);
        card.set_valign(gtk::Align::Start);

        let header = row();
        let shield = label("󰒃", "vpn-shield");
        let title = label("ExpressVPN", "vpn-title");
        title.set_hexpand(true);
        title.set_xalign(0.);
        let close = button("󰅖", "Close (Escape)");
        close.add_css_class("vpn-icon-button");
        header.append(&shield);
        header.append(&title);
        header.append(&close);
        let stack = gtk::Stack::new();
        stack.set_transition_type(gtk::StackTransitionType::SlideLeftRight);
        stack.set_transition_duration(160);
        stack.set_vexpand(true);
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
        let duration = label("", "vpn-secondary");
        let power_block = column();
        power_block.set_spacing(3);
        power_block.set_halign(gtk::Align::Center);
        power_block.append(&power);
        power_block.append(&spinner);
        power_block.append(&status);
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
        location_text.append(&label("VPN Location", "vpn-secondary"));
        let location = label("Unavailable", "vpn-location");
        location.set_xalign(0.);
        location_text.append(&location);
        let change = button("Change  ›", "Select a VPN server");
        change.add_css_class("vpn-change-button");
        server_contents.append(&location_flag);
        server_contents.append(&location_text);
        server_contents.append(&change);
        server.set_child(Some(&server_contents));
        dashboard.append(&server);
        let info = column();
        info.add_css_class("vpn-section");
        info.set_spacing(8);
        let info_header = row();
        let info_title = label("Current public IP", "vpn-primary");
        info_title.set_hexpand(true);
        info_title.set_xalign(0.);
        info_header.append(&info_title);
        let copy = button("󰆏", "Copy verified IP");
        let refresh = button("󰑐", "Refresh public IP");
        copy.add_css_class("vpn-icon-button");
        refresh.add_css_class("vpn-icon-button");
        info_header.append(&copy);
        info_header.append(&refresh);
        info.append(&info_header);
        let public_ip = label("Unavailable", "vpn-ip-address");
        public_ip.set_xalign(0.);
        public_ip.set_selectable(true);
        info.append(&public_ip);
        let divider = gtk::Separator::new(gtk::Orientation::Horizontal);
        divider.add_css_class("vpn-divider");
        info.append(&divider);
        let city_value = label("Unavailable", "vpn-detail-value");
        let country_value = label("Unavailable", "vpn-detail-value");
        let region_value = label("Unavailable", "vpn-detail-value");
        let timezone_value = label("Unavailable", "vpn-detail-value");
        let org_value = label("Unavailable", "vpn-detail-value");
        for (name, value) in [
            ("Country", &country_value),
            ("City", &city_value),
            ("Region", &region_value),
            ("Timezone", &timezone_value),
            ("ISP / Org", &org_value),
        ] {
            let detail = row();
            detail.add_css_class("vpn-detail-row");
            let key = label(name, "vpn-secondary");
            key.set_xalign(0.);
            key.set_hexpand(true);
            value.set_xalign(1.);
            value.set_hexpand(true);
            detail.append(&key);
            detail.append(value);
            info.append(&detail);
        }
        let protocol_card = column();
        protocol_card.add_css_class("vpn-section");
        protocol_card.set_spacing(2);
        let protocol_label = label("Protocol", "vpn-secondary");
        protocol_label.set_xalign(0.);
        protocol_card.append(&protocol_label);
        let protocol = label("Unavailable", "vpn-protocol");
        protocol.set_xalign(0.);
        protocol.set_halign(gtk::Align::Fill);
        protocol_card.append(&protocol);
        let protection = label("󰒃  System-wide VPN protection", "vpn-secondary");
        dashboard.append(&info);
        dashboard.append(&protocol_card);
        dashboard.append(&protection);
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
        let location_close = button("󰅖", "Close (Escape)");
        location_close.add_css_class("vpn-icon-button");
        location_header.append(&back);
        location_header.append(&location_title);
        location_header.append(&location_close);
        locations.append(&location_header);
        let search = gtk::SearchEntry::new();
        search.set_placeholder_text(Some("Search country or city"));
        locations.append(&search);
        let list = gtk::Box::new(gtk::Orientation::Vertical, 3);
        list.set_vexpand(true);
        let smart = button("", "Connect to ExpressVPN Smart Location");
        smart.add_css_class("vpn-smart-location");
        smart.set_halign(gtk::Align::Fill);
        let smart_contents = row();
        let bolt = label("ϟ", "vpn-smart-icon");
        bolt.set_width_request(24);
        let smart_name = label("Smart Location", "vpn-list-name");
        smart_name.set_xalign(0.);
        smart_name.set_hexpand(true);
        let smart_subtitle = label("Automatically choose the best server", "vpn-secondary");
        smart_subtitle.set_xalign(0.);
        let smart_text = column();
        smart_text.set_spacing(1);
        smart_text.set_hexpand(true);
        smart_text.append(&smart_name);
        smart_text.append(&smart_subtitle);
        smart_contents.append(&bolt);
        smart_contents.append(&smart_text);
        smart_contents.append(&label("›", "vpn-secondary"));
        smart.set_child(Some(&smart_contents));
        smart.set_visible(false);
        locations.append(&smart);
        let location_scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&list)
            .build();
        locations.append(&location_scroll);
        let retry = button("↻  Reload locations", "Reload locations from ExpressVPN");
        retry.set_halign(gtk::Align::Start);
        retry.add_css_class("vpn-reload");
        locations.append(&retry);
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
            .halign(gtk::Align::End)
            .valign(gtk::Align::Start)
            .build();
        card_scroll.set_margin_top(46);
        card_scroll.set_margin_end(8);
        card_scroll.set_max_content_height(680);
        overlay.add_overlay(&card_scroll);
        window.set_child(Some(&overlay));
        action(&outside, c, |c| c.hide());
        action(&close, c, |c| c.hide());
        action(&power, c, |c| c.operate(None));
        action(&refresh, c, |c| c.refresh_ip());
        action(&copy, c, |c| {
            if let Some(ip) = c.model.borrow().info.as_ref()
                && let Some(display) = gdk::Display::default()
            {
                display.clipboard().set_text(&ip.ip.to_string());
            }
        });
        let s = stack.clone();
        action(&change, c, move |c| {
            s.set_visible_child_name("locations");
            c.load_regions();
        });
        action(&server, c, move |c| {
            let stack = c.ui.borrow().as_ref().map(|ui| ui.stack.clone());
            if let Some(stack) = stack {
                stack.set_visible_child_name("locations");
            }
            c.load_regions();
        });
        let s = stack.clone();
        back.connect_clicked(move |_| s.set_visible_child_name("dashboard"));
        let s = stack.clone();
        location_close.connect_clicked(move |_| s.set_visible_child_name("dashboard"));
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
            protocol,
            error,
            power,
            spinner,
            copy,
            refresh,
            smart,
            stack,
            list,
            search,
            list_key: Default::default(),
            card: card_scroll,
        }
    }
    pub fn render(&self, c: &Controller) {
        let m = c.model.borrow();
        self.status.set_text(m.connection.label());
        for class in ["connected", "disconnected", "connecting", "unknown"] {
            self.power.remove_css_class(class);
        }
        self.power.add_css_class(m.connection.class());
        self.power
            .set_sensitive(!c.busy.get() && m.connection.operable());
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
        } else {
            self.public_ip.set_text(&m.ip_message);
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
        self.copy.set_sensitive(m.info.is_some());
        self.refresh
            .set_sensitive(m.connection.stable() && !c.busy.get());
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
                let height = monitor[if rotated { "width" } else { "height" }]
                    .as_f64()
                    .unwrap_or(1080.)
                    / scale;
                Ok::<_, String>((
                    name,
                    top as i32,
                    // Anchor consistently to the monitor's right edge. The
                    // computed top coordinate remains the Waybar bottom + 8px.
                    8,
                    height as i32,
                ))
            }
            .await;
            if !this.opening.get() {
                return;
            }
            if this.ui.borrow().is_none() {
                this.ui.replace(Some(Ui::new(&this)));
            }
            if let Some(ui) = this.ui.borrow().as_ref() {
                if let Ok((name, top, right, height)) = geometry {
                    if let Some(display) = gdk::Display::default() {
                        for object in display.monitors().iter::<gdk::Monitor>().flatten() {
                            if object.connector().as_deref() == Some(&name) {
                                ui.window.set_monitor(Some(&object));
                                break;
                            }
                        }
                    }
                    ui.card.set_margin_top(top);
                    ui.card.set_margin_end(right);
                    // Bound the whole card on small/scaled screens.
                    ui.stack.set_size_request(-1, -1);
                    ui.stack.set_vexpand(true);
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
