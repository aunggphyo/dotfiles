use super::{
    backend::{self, Connection},
    ip,
    state::Controller,
};
use crate::vpn::{
    dashboard::{ConnectionView, Dashboard},
    outline::backend as outline,
};
use gtk4::{self as gtk, gdk, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::{rc::Rc, time::Duration};

pub struct Ui {
    pub window: gtk::ApplicationWindow,
    common: Dashboard,
    outline: Rc<crate::vpn::outline::panel::Panel>,
    location: gtk::Label,
    location_flag: gtk::Label,
    error: gtk::Label,
    smart: gtk::Button,
    providers: gtk::Stack,
    stack: gtk::Stack,
    list: gtk::Box,
    search: gtk::SearchEntry,
    list_key: std::cell::RefCell<String>,
    card: gtk::ScrolledWindow,
}
pub(super) use crate::vpn::dashboard::{button, label};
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
        let stack = gtk::Stack::new();
        stack.set_transition_type(gtk::StackTransitionType::SlideLeftRight);
        stack.set_transition_duration(160);
        let common = Dashboard::new();
        card.append(&header);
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
        common
            .widget
            .insert_child_after(&server, Some(&common.power_block));
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&common.widget)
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
        let express = column();
        express.append(&stack);
        let error = label("", "vpn-error");
        error.set_selectable(true);
        express.append(&error);
        let outline = crate::vpn::outline::panel::Panel::new();
        let providers = gtk::Stack::new();
        providers.set_vhomogeneous(false);
        providers.add_titled(&outline.dashboard.widget, Some("outline"), "Outline");
        providers.add_titled(&express, Some("express"), "ExpressVPN");
        let tabs = gtk::StackSwitcher::new();
        tabs.set_stack(Some(&providers));
        tabs.add_css_class("vpn-provider-tabs");
        tabs.set_valign(gtk::Align::Center);
        header.append(&tabs);
        // Let the desktop authentication agent take keyboard focus.
        window.set_keyboard_mode(KeyboardMode::OnDemand);
        card.append(&providers);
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
        action(&common.power, c, |c| {
            if c.can_cancel() {
                c.cancel();
            } else {
                c.operate(None);
            }
        });
        action(&common.cancel, c, |c| c.cancel());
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
            common,
            outline,
            location,
            location_flag,
            error,
            smart,
            providers,
            stack,
            list,
            search,
            list_key: Default::default(),
            card: card_scroll,
        }
    }
    pub fn render(&self, c: &Controller) {
        self.outline.refresh();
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
        self.location.set_text(&if m.region.is_empty() {
            "Unavailable".into()
        } else {
            backend::location(&m.region)
        });
        self.location_flag.set_text(&ip::region_flag(&m.region));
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
fn default_tab(outline: Option<&outline::State>, express: Connection) -> &'static str {
    match (outline, express) {
        (Some(outline::State::Connecting), _) => "outline",
        (_, Connection::Connecting | Connection::Reconnecting) => "express",
        (Some(outline::State::Connected), _) => "outline",
        (_, Connection::Connected) => "express",
        _ => "outline",
    }
}

impl Controller {
    pub fn hide(&self) {
        self.opening.set(false);
        if let Some(ui) = self.ui.borrow().as_ref() {
            ui.window.set_visible(false);
            ui.dashboard();
            ui.search.set_text("");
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
            // At login the background ExpressVPN monitor may still be starting.
            let mut express = this.model.borrow().connection;
            if express == Connection::Unknown
                && let Ok(Ok(state)) = glib::future_with_timeout(
                    Duration::from_secs(1),
                    backend::cli(&["get", "connectionstate"]),
                )
                .await
            {
                express = Connection::parse(state.trim());
            }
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
                let outline = outline::status().ok();
                ui.providers
                    .set_visible_child_name(default_tab(outline.as_ref(), express));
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

#[cfg(test)]
mod tests {
    use super::{Connection, default_tab, outline::State};

    #[test]
    fn opening_prefers_connecting_then_connected_then_outline() {
        for (outline, express, expected) in [
            (State::Connected, Connection::Disconnected, "outline"),
            (State::Disconnected, Connection::Connected, "express"),
            (State::Connecting, Connection::Connected, "outline"),
            (State::Connected, Connection::Reconnecting, "express"),
            (State::Disconnected, Connection::Connecting, "express"),
            (State::Connected, Connection::Connected, "outline"),
            (State::Disconnected, Connection::Disconnected, "outline"),
        ] {
            assert_eq!(default_tab(Some(&outline), express), expected);
        }
    }
}
