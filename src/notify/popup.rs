//! Warm dispatch from the existing notification service. Keep compositor and
//! Quickshell socket I/O off the GTK thread, including acknowledgement waits.
use crate::{
    waybar::{battery, calendar},
    workflows::runtime,
};
use serde_json::{Value, json};

pub(super) enum Request {
    Quick(String, i32, i32, bool),
    Center(String, i32, bool),
    Shell(&'static str, Value, bool),
}

pub(super) fn prepare(name: &str, center_width: f64) -> crate::common::Result<Request> {
    use Request::*;
    let (width, gap) = match name {
        "launcher" => return Ok(Shell("launcher", json!([]), false)),
        "search" => return Ok(Shell("search", json!([]), false)),
        "workspaceLayout" => return Ok(Shell("workspaceLayout", json!([]), false)),
        "quick" => (350., 6.),
        "center" => (center_width, 0.),
        "network" | "bluetooth" => (330., 8.),
        "batteryMenu" => (290., 8.),
        "calendar" => {
            let [m, c, l] = runtime::popup_geometry()?;
            let (screen, top, bottom) = calendar::placement(&m, &c, &l)?;
            return Ok(Shell("calendar", json!([screen, top, bottom]), true));
        }
        _ => return crate::common::fail("Unknown popup"),
    };
    let [m, c, l] = runtime::popup_geometry()?;
    let (screen, top, left, bottom) = battery::placement_with_size(&m, &c, &l, width, gap)?;
    Ok(match name {
        "quick" => Quick(screen, top as i32, left as i32, bottom),
        "center" => Center(screen, left as i32, bottom),
        "batteryMenu" => Shell("batteryMenu", json!([screen, top, left, bottom]), true),
        _ => Shell(
            "connectivity",
            json!([name, screen, top, left, bottom]),
            true,
        ),
    })
}
