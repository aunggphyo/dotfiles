//! Desktop service calls use GIO, which the launcher already links.
use crate::common::Result;
use gio::{
    DBusConnection,
    glib::{Variant, VariantDict, variant::ToVariant},
};

pub fn connect(kind: gio::BusType) -> Result<DBusConnection> {
    Ok(gio::bus_get_sync(kind, gio::Cancellable::NONE)?)
}

pub fn call(
    bus: &DBusConnection,
    name: &str,
    path: &str,
    interface: &str,
    method: &str,
    args: Option<&Variant>,
) -> Result<Variant> {
    Ok(bus.call_sync(
        Some(name),
        path,
        interface,
        method,
        args,
        None,
        gio::DBusCallFlags::NONE,
        2000,
        gio::Cancellable::NONE,
    )?)
}

pub fn properties(
    bus: &DBusConnection,
    name: &str,
    path: &str,
    interface: &str,
) -> Result<VariantDict> {
    let result = call(
        bus,
        name,
        path,
        "org.freedesktop.DBus.Properties",
        "GetAll",
        Some(&(interface,).to_variant()),
    )?;
    Ok(VariantDict::new(Some(&result.child_value(0))))
}

// Subscribe before the first snapshot. The caller owns the returned subscriptions.
pub fn watch_properties(
    bus: &DBusConnection,
    sender: Option<&str>,
    path: &str,
    interface: &str,
    update: impl Fn() + 'static,
) -> gio::SignalSubscription {
    bus.subscribe_to_signal(
        sender,
        Some("org.freedesktop.DBus.Properties"),
        Some("PropertiesChanged"),
        Some(path),
        Some(interface),
        gio::DBusSignalFlags::NONE,
        move |_| update(),
    )
}
pub fn watch_owners(
    bus: &DBusConnection,
    update: impl Fn(&str) + 'static,
) -> gio::SignalSubscription {
    bus.subscribe_to_signal(
        Some("org.freedesktop.DBus"),
        Some("org.freedesktop.DBus"),
        Some("NameOwnerChanged"),
        Some("/org/freedesktop/DBus"),
        None,
        gio::DBusSignalFlags::NONE,
        move |signal| {
            if let Some(name) = signal.parameters.child_value(0).str() {
                update(name);
            }
        },
    )
}
