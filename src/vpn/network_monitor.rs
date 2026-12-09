//! Watch device transitions independently of the popup. NetworkManager signals
//! are hints: only changes to the activated Wi-Fi device/profile set matter.
use super::{
    express::{backend, state::VpnManager},
    network::Event,
    outline,
};
use gtk4::{gio, glib, prelude::*};
use std::{cell::Cell, path::Path, rc::Rc, time::Duration};

#[derive(Default)]
pub struct NetworkMonitor {
    files: Vec<gio::FileMonitor>,
    signals: Vec<gio::SignalSubscription>,
}

impl NetworkMonitor {
    pub fn start(c: &Rc<VpnManager>) -> Self {
        let mut monitor = Self::default();
        let mut dirs = vec![(
            std::path::PathBuf::from("/run"),
            vec!["outline-vpn.ready", "outline-vpn"],
        )];
        if let Ok(dir) = outline::backend::runtime() {
            dirs.push((dir, vec!["state", "last-cancel"]));
        }
        for (dir, names) in dirs {
            if let Ok(file_monitor) = gio::File::for_path(dir)
                .monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
            {
                let weak = Rc::downgrade(c);
                file_monitor.connect_changed(move |_, file, other, _| {
                    if [Some(file), other]
                        .into_iter()
                        .flatten()
                        .filter_map(|f| f.basename())
                        .any(|p| names.iter().any(|n| p == Path::new(n)))
                        && let Some(c) = weak.upgrade()
                    {
                        c.observe_outline();
                    }
                });
                monitor.files.push(file_monitor);
            }
        }
        c.observe_outline();
        let generation = Rc::new(Cell::new(0u64));
        let weak = Rc::downgrade(c);
        let sample = Rc::new(move || {
            let id = generation.get() + 1;
            generation.set(id);
            let generation = generation.clone();
            let weak = weak.clone();
            glib::spawn_future_local(async move {
                glib::timeout_future(Duration::from_millis(100)).await;
                if generation.get() != id {
                    return;
                }
                let result = backend::command(
                    "env",
                    &[
                        "LC_ALL=C",
                        "nmcli",
                        "-t",
                        "-f",
                        "TYPE,STATE,DEVICE,CON-UUID",
                        "device",
                        "status",
                    ],
                    5,
                )
                .await;
                if let Ok(text) = result
                    && generation.get() == id
                    && let Some(c) = weak.upgrade()
                {
                    c.network_event(match wifi_profiles(&text) {
                        Some(ids) => Event::Wifi(ids),
                        None => Event::WifiChanging,
                    });
                }
            });
        });
        if let Ok(bus) = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE) {
            let nm = "org.freedesktop.NetworkManager";
            for (sender, interface, signal, arg) in [
                (
                    nm,
                    "org.freedesktop.NetworkManager.Device",
                    "StateChanged",
                    None,
                ),
                (nm, "org.freedesktop.NetworkManager", "DeviceRemoved", None),
                (nm, "org.freedesktop.NetworkManager", "DeviceAdded", None),
                (
                    "org.freedesktop.DBus",
                    "org.freedesktop.DBus",
                    "NameOwnerChanged",
                    Some(nm),
                ),
            ] {
                let sample = sample.clone();
                monitor.signals.push(bus.subscribe_to_signal(
                    Some(sender),
                    Some(interface),
                    Some(signal),
                    None,
                    arg,
                    gio::DBusSignalFlags::NONE,
                    move |_| sample(),
                ));
            }
        }
        sample();
        monitor
    }
}
/// None means that a Wi-Fi device is still associating or tearing down.
fn wifi_profiles(text: &str) -> Option<Vec<String>> {
    let mut ids = Vec::new();
    for line in text.lines() {
        let mut fields = line.splitn(3, ':');
        if fields.next() != Some("wifi") {
            continue;
        }
        let state = fields.next()?;
        if state.starts_with("connecting") || state.starts_with("disconnecting") {
            return None;
        }
        if matches!(state, "connected" | "connected (externally)") {
            ids.push(fields.next()?.to_owned());
        }
    }
    ids.sort();
    ids.dedup();
    Some(ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unrelated_device_signals_and_association_progress_do_not_change_wifi_identity() {
        let connected = "wifi:connected:wlan0:profile-1";
        assert_eq!(
            wifi_profiles(connected),
            wifi_profiles(&format!(
                "ethernet:connected:eth0:wired\n{connected}\ntun:connected:tun0:tunnel"
            ))
        );
        assert!(
            wifi_profiles("wifi:connecting (getting IP configuration):wlan0:profile-1").is_none()
        );
        assert_eq!(wifi_profiles("wifi:disconnected:wlan0:"), Some(vec![]));
        assert_ne!(
            wifi_profiles(connected),
            wifi_profiles("wifi:connected:wlan0:profile-2")
        );
    }
}
