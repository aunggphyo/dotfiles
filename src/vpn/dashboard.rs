use super::{ip, network::NetworkStateManager};
use gtk4::{self as gtk, prelude::*};

#[derive(Clone, Copy)]
pub struct ConnectionView<'a> {
    pub status: &'a str,
    pub class: &'a str,
    pub action: &'a str,
    pub enabled: bool,
    pub transitioning: bool,
}

pub struct ProviderView {
    pub widget: gtk::Box,
    pub power: gtk::Button,
    status: gtk::Label,
    spinner: gtk::Spinner,
}
pub struct VpnInfoCard {
    pub widget: gtk::Box,
    public_ip: gtk::Label,
    country_value: gtk::Label,
    org_value: gtk::Label,
    verified_value: gtk::Label,
    protocol: gtk::Label,
}
pub(crate) fn label(text: &str, class: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.add_css_class(class);
    l.set_wrap(true);
    l.set_max_width_chars(44);
    l
}
pub(crate) fn button(text: &str, tooltip: &str) -> gtk::Button {
    let b = gtk::Button::with_label(text);
    b.set_tooltip_text(Some(tooltip));
    b
}
fn info_row(name: &str, value: &gtk::Label) -> gtk::Box {
    let detail = gtk::Box::new(gtk::Orientation::Horizontal, 8);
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
impl ProviderView {
    pub fn new() -> Self {
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let power = button("󰐥", "Connect or disconnect VPN");
        power.add_css_class("vpn-power");
        power.set_halign(gtk::Align::Center);
        power.set_size_request(104, 104);
        let spinner = gtk::Spinner::new();
        spinner.set_halign(gtk::Align::Center);
        let status = label("Unknown", "vpn-status");
        let power_block = gtk::Box::new(gtk::Orientation::Vertical, 2);
        power_block.set_spacing(2);
        power_block.set_halign(gtk::Align::Center);
        power_block.append(&power);
        power_block.append(&spinner);
        power_block.append(&status);
        widget.append(&power_block);
        Self {
            widget,
            power,
            status,
            spinner,
        }
    }
    pub fn set_connection(&self, view: ConnectionView<'_>) {
        self.status.set_text(view.status);
        for class in ["connected", "disconnected", "connecting", "unknown"] {
            self.power.remove_css_class(class);
        }
        self.power.add_css_class(view.class);
        self.power.set_tooltip_text(Some(view.action));
        self.power
            .update_property(&[gtk::accessible::Property::Label(view.action)]);
        self.power.set_sensitive(view.enabled);
        self.spinner.set_visible(view.transitioning);
        self.spinner.set_spinning(view.transitioning);
    }
}
impl VpnInfoCard {
    pub fn new() -> Self {
        let info = gtk::Box::new(gtk::Orientation::Vertical, 4);
        info.add_css_class("vpn-section");
        info.set_spacing(4);
        let public_ip = label("Unavailable", "vpn-detail-value");
        public_ip.set_selectable(true);
        let country_value = label("Unavailable", "vpn-detail-value");
        let org_value = label("Unavailable", "vpn-detail-value");
        let verified_value = label("Unavailable", "vpn-detail-value");
        let protocol = label("Unavailable", "vpn-detail-value");
        for (name, value) in [
            ("IP Address", &public_ip),
            ("Country", &country_value),
            ("ISP / Org", &org_value),
            ("Verified by", &verified_value),
            ("Protocol", &protocol),
        ] {
            info.append(&info_row(name, value));
        }

        Self {
            widget: info,
            public_ip,
            country_value,
            org_value,
            verified_value,
            protocol,
        }
    }
    pub fn set_info(&self, network: &NetworkStateManager, protocol: &str, connected: bool) {
        self.protocol.set_text(protocol);
        self.public_ip.set_tooltip_text(network.error());
        if let Some(info) = network.current() {
            self.public_ip.set_text(&info.ip.to_string());
            self.country_value.set_text(
                &info
                    .country
                    .as_deref()
                    .map(|code| format!("{} {}", ip::flag(code), ip::country_name(code)))
                    .unwrap_or_else(|| "Unavailable".into()),
            );
            let org = ip::field(&info.org);
            self.org_value.set_text(org);
            self.org_value.set_tooltip_text(Some(org));
            self.verified_value.set_text(info.source);
            self.verified_value.set_tooltip_text(Some(info.source));
        } else {
            self.public_ip.set_text(network.message());
            self.verified_value.set_text("Unavailable");
            self.verified_value.set_tooltip_text(None);
            for value in [&self.country_value, &self.org_value] {
                value.set_text("Unavailable");
                value.set_tooltip_text(None);
            }
        }
        self.public_ip.remove_css_class("vpn-ip-connected");
        if connected {
            self.public_ip.add_css_class("vpn-ip-connected");
        }
    }
}
