//! Native GTK 3 tooltip leases, owned by the popup that is actually visible.
use crate::{bus, common::Result};
use gio::{DBusConnection, glib::variant::ToVariant};
use std::{
    env,
    io::{BufRead, Read, Write},
    path::PathBuf,
};

const PREFIX: &str = "org.arch.Waybar.Tooltips.p";
const PATH: &str = "/org/arch/Waybar/Tooltips";
const IFACE: &str = "org.arch.Waybar.Tooltips";
pub(crate) const INSTALL_PATH: &str = ".local/lib/arch/waybar-tooltips.so";
pub(crate) const MODULE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/waybar-tooltips.so"));
pub struct Guard {
    bus: DBusConnection,
    tokens: Vec<(String, u32)>,
    async_release: bool,
}
impl Guard {
    /// Never block GTK input handling on Waybar or the session bus.
    pub async fn acquire_async(module: &str) -> Result<Self> {
        let bus = gio::bus_get_future(gio::BusType::Session).await?;
        let names = bus
            .call_future(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "ListNames",
                None,
                None,
                gio::DBusCallFlags::NONE,
                2000,
            )
            .await?;
        let mut guard = Self {
            bus,
            tokens: Vec::new(),
            async_release: true,
        };
        for name in names
            .child_value(0)
            .get::<Vec<String>>()
            .ok_or("Invalid bus names")?
        {
            if name.starts_with(PREFIX) {
                let result = guard
                    .bus
                    .call_future(
                        Some(&name),
                        PATH,
                        IFACE,
                        "Acquire",
                        Some(&(module,).to_variant()),
                        None,
                        gio::DBusCallFlags::NONE,
                        2000,
                    )
                    .await?;
                guard.tokens.push((name, result.child_get(0)));
            }
        }
        Ok(guard)
    }
    pub fn acquire(module: &str) -> Result<Self> {
        let bus = bus::connect(gio::BusType::Session)?;
        let names = bus::call(
            &bus,
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "ListNames",
            None,
        )?;
        let mut guard = Self {
            bus,
            tokens: Vec::new(),
            async_release: false,
        };
        for name in names
            .child_value(0)
            .get::<Vec<String>>()
            .ok_or("Invalid bus names")?
        {
            if name.starts_with(PREFIX) {
                let result = bus::call(
                    &guard.bus,
                    &name,
                    PATH,
                    IFACE,
                    "Acquire",
                    Some(&(module,).to_variant()),
                )?;
                guard.tokens.push((name, result.child_get(0)));
            }
        }
        Ok(guard)
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        for (name, token) in &self.tokens {
            if !self.async_release {
                let _ = bus::call(
                    &self.bus,
                    name,
                    PATH,
                    IFACE,
                    "Release",
                    Some(&(*token,).to_variant()),
                );
                continue;
            }
            // Queue Release on the same connection, preserving ordering with
            // the next Acquire without waiting in a hide/input callback.
            self.bus.call(
                Some(name),
                PATH,
                IFACE,
                "Release",
                Some(&(*token,).to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                2000,
                gio::Cancellable::NONE,
                |_| {},
            );
        }
    }
}
/// The optional protocol reuses the existing helper and bus connection while a
/// cached QML popup is hidden. Each acknowledgement echoes its session revision.
pub fn helper(args: &[String]) -> Result<()> {
    let (module, persistent) = match args {
        [module] => (module, false),
        [module, flag] if flag == "--persistent" => (module, true),
        _ => return crate::common::fail("Expected popup module name [--persistent]"),
    };
    let mut guard = Some(Guard::acquire(module)?);
    println!("{}", if persistent { "ready 0" } else { "ready" });
    std::io::stdout().flush()?;
    if persistent {
        // Hold the shared connection even after releasing the current lease.
        let _bus = bus::connect(gio::BusType::Session)?;
        for line in std::io::stdin().lock().lines() {
            let line = line?;
            let mut words = line.split_whitespace();
            match (words.next(), words.next()) {
                (Some("acquire"), Some(revision)) => {
                    if guard.is_none() {
                        guard = Some(Guard::acquire(module)?);
                    }
                    println!("ready {revision}");
                }
                (Some("release"), Some(revision)) => {
                    guard.take();
                    println!("released {revision}");
                }
                _ => continue,
            }
            std::io::stdout().flush()?;
        }
    } else {
        let mut buffer = [0; 64];
        while std::io::stdin().read(&mut buffer)? != 0 {}
    }
    Ok(())
}
/// Install the embedded GTK module atomically. GTK 3 stays outside this GTK 4 binary.
pub fn install() -> Result<PathBuf> {
    let path = crate::common::home()?.join(INSTALL_PATH);
    if std::fs::read(&path).ok().as_deref() != Some(MODULE) {
        crate::common::write_atomic(&path, MODULE)?;
    }
    Ok(path)
}
pub fn modules() -> Result<String> {
    let path = install()?;
    Ok(match env::var("GTK_MODULES") {
        Ok(existing) if !existing.is_empty() => format!("{existing}:{}", path.display()),
        _ => path.to_string_lossy().into_owned(),
    })
}
