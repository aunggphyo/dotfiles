//! Native GTK 3 tooltip leases, owned by the popup that is actually visible.
use crate::{bus, common::Result};
use gio::{DBusConnection, glib::variant::ToVariant};
use std::{
    env,
    io::{Read, Write},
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
}
impl Guard {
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
            let _ = bus::call(
                &self.bus,
                name,
                PATH,
                IFACE,
                "Release",
                Some(&(*token,).to_variant()),
            );
        }
    }
}
/// Quickshell keeps this Process alive until the panel becomes invisible.
/// Ready is printed only after every Waybar has hidden/cancelled its tooltip.
pub fn helper(args: &[String]) -> Result<()> {
    let [module] = args else {
        return crate::common::fail("Expected popup module name");
    };
    let _guard = Guard::acquire(module)?;
    println!("ready");
    std::io::stdout().flush()?;
    let mut buffer = [0; 64];
    while std::io::stdin().read(&mut buffer)? != 0 {}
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
