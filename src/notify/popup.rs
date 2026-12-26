//! Warm dispatch from the existing notification service. Keep compositor and
//! Quickshell socket I/O off the GTK thread, including acknowledgement waits.
use crate::{
    waybar::popup::{self, Placement},
    workflows::runtime,
};
use serde_json::{Value, json};

pub(super) enum Request {
    Quick(Placement),
    Center(Placement),
    Shell(&'static str, Value, bool),
}

pub(super) fn prepare(name: &str) -> crate::common::Result<Request> {
    use Request::*;
    match name {
        "launcher" => return Ok(Shell("launcher", json!([]), false)),
        "search" => return Ok(Shell("search", json!([]), false)),
        "workspaceLayout" => return Ok(Shell("workspaceLayout", json!([]), false)),
        "quick" | "center" | "network" | "bluetooth" | "batteryMenu" | "calendar" => {}
        _ => return crate::common::fail("Unknown popup"),
    }
    let [m, c, l] = runtime::popup_geometry()?;
    let a = popup::placement(&m, &c, &l)?;
    Ok(match name {
        "quick" => Quick(a),
        "center" => Center(a),
        "calendar" => Shell("calendar", json!([a.screen, a.distance, a.bottom]), true),
        "batteryMenu" => Shell(
            "batteryMenu",
            json!([a.screen, a.distance, a.left(popup::BATTERY_WIDTH), a.bottom]),
            true,
        ),
        _ => Shell(
            "connectivity",
            json!([
                name,
                a.screen,
                a.distance,
                a.left(popup::CONNECTIVITY_WIDTH),
                a.bottom
            ]),
            true,
        ),
    })
}

// The explicit D-Bus methods accept legacy left coordinates. Waybar menus
// use a native right anchor, independent of the GTK widget's measured width.
pub(super) struct Anchor {
    pub screen: String,
    pub distance: Option<i32>,
    pub left: Option<i32>,
    pub bottom: bool,
}

impl From<Placement> for Anchor {
    fn from(p: Placement) -> Self {
        Self {
            screen: p.screen,
            distance: Some(p.distance),
            left: None,
            bottom: p.bottom,
        }
    }
}

impl Anchor {
    pub fn apply(&self, window: &gtk4::Window) {
        use gtk4_layer_shell::{Edge, LayerShell};
        // Absolute distances already include Waybar. With no absolute distance
        // layer shell accounts for the exclusive zone itself.
        window.set_exclusive_zone(if self.distance.is_some() { -1 } else { 0 });
        window.set_anchor(Edge::Left, self.left.is_some());
        window.set_anchor(Edge::Right, self.left.is_none());
        window.set_margin(Edge::Left, self.left.unwrap_or(0));
        window.set_margin(
            Edge::Right,
            if self.left.is_none() { popup::INSET } else { 0 },
        );
        window.set_anchor(Edge::Top, !self.bottom);
        window.set_anchor(Edge::Bottom, self.bottom);
        let offset = self.distance.unwrap_or(popup::GAP) - super::motion::TOKENS.popup_enter_offset;
        window.set_margin(Edge::Top, if self.bottom { 0 } else { offset });
        window.set_margin(Edge::Bottom, if self.bottom { offset } else { 0 });
    }
}
