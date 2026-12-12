//! Native fast paths for existing Arch services. Unavailable services retain the
//! existing command-line fallbacks; an ambiguous timeout never duplicates delivery.
use crate::common::Result;
use gio::glib::variant::ToVariant;
use std::{collections::HashMap, path::Path};

pub fn screenshot(path: &Path) -> Result<bool> {
    let bus = match crate::bus::connect(gio::BusType::Session) {
        Ok(bus) => bus,
        Err(_) => return Ok(false),
    };
    let capabilities = bus.call_sync(
        Some(super::dbus::CTRL_BUS),
        super::dbus::NOTIF_PATH,
        super::dbus::NOTIF_IFACE,
        "GetCapabilities",
        None,
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        500,
        gio::Cancellable::NONE,
    );
    if !capabilities
        .ok()
        .and_then(|v| v.child_value(0).get::<Vec<String>>())
        .is_some_and(|caps| caps.iter().any(|s| s == "x-arch-screenshot-actions"))
    {
        return Ok(false);
    }
    let hints = HashMap::from([
        ("category", "screenshot.saved".to_variant()),
        (
            "x-arch-screenshot-path",
            path.to_string_lossy().as_ref().to_variant(),
        ),
        ("x-arch-sound", "screenshot".to_variant()),
        ("urgency", 1u8.to_variant()),
    ]);
    let actions = vec![
        "folder",
        "Open Folder",
        "action1",
        "Open",
        "action2",
        "Delete",
    ];
    let body = gio::glib::markup_escape_text(
        path.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Screenshot"),
    );
    let result = bus.call_sync(
        Some(super::dbus::CTRL_BUS),
        super::dbus::NOTIF_PATH,
        super::dbus::NOTIF_IFACE,
        "Notify",
        Some(
            &(
                "Arch",
                0u32,
                crate::icons::symbolic("camera-photo-symbolic"),
                "Screenshot saved",
                body.as_str(),
                actions,
                hints,
                3000i32,
            )
                .to_variant(),
        ),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        1000,
        gio::Cancellable::NONE,
    );
    match result {
        Ok(value) => {
            super::trace::mark("screenshot_native_reply", value.child_get(0));
            Ok(true)
        }
        Err(error) if unavailable(&error) => Ok(false),
        Err(error) => Err(error.into()),
    }
}
pub fn play_sound(kind: &str) -> bool {
    let Ok(bus) = crate::bus::connect(gio::BusType::Session) else {
        return false;
    };
    // Explicit user feedback (e.g. volume OSD) retains its existing DND bypass.
    match bus.call_sync(
        Some(super::dbus::CTRL_BUS),
        super::dbus::CTRL_PATH,
        super::dbus::CTRL_IFACE,
        "PlaySound",
        Some(&(kind,).to_variant()),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        1000,
        gio::Cancellable::NONE,
    ) {
        Ok(_) => true,
        Err(error) => !unavailable(&error),
    }
}
/// Release an existing GTK grab before a Waybar layer requests focus.
pub(crate) fn dismiss_panels() {
    if let Ok(bus) = crate::bus::connect(gio::BusType::Session) {
        let _ = bus.call_sync(
            Some(super::dbus::CTRL_BUS),
            super::dbus::CTRL_PATH,
            super::dbus::CTRL_IFACE,
            "DismissPanels",
            None,
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            100,
            gio::Cancellable::NONE,
        );
    }
}
fn unavailable(error: &gio::glib::Error) -> bool {
    matches!(
        error.kind::<gio::DBusError>(),
        Some(
            gio::DBusError::ServiceUnknown
                | gio::DBusError::NameHasNoOwner
                | gio::DBusError::UnknownMethod
                | gio::DBusError::UnknownObject
        )
    )
}

/// Shared native notification submission for system workflows. Returns false only
/// when no delivery occurred and a notify-send fallback is safe.
pub fn notify(
    summary: &str,
    body: &str,
    icon: &str,
    mut hints: HashMap<&str, gio::glib::Variant>,
) -> bool {
    hints.entry("urgency").or_insert_with(|| 0u8.to_variant());
    let Ok(bus) = crate::bus::connect(gio::BusType::Session) else {
        return false;
    };
    match bus.call_sync(
        Some(super::dbus::NOTIF_BUS),
        super::dbus::NOTIF_PATH,
        super::dbus::NOTIF_IFACE,
        "Notify",
        Some(
            &(
                "Arch",
                0u32,
                icon,
                summary,
                body,
                Vec::<String>::new(),
                hints,
                -1i32,
            )
                .to_variant(),
        ),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        1000,
        gio::Cancellable::NONE,
    ) {
        Ok(_) => true,
        Err(error) => !unavailable(&error),
    }
}
