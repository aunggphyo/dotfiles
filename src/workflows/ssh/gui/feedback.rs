//! Desktop feedback never includes backend error strings or form contents.
use super::*;
use crate::notify::dbus::{NOTIF_BUS, NOTIF_IFACE, NOTIF_PATH};
use std::{cell::RefCell, collections::BTreeMap, path::PathBuf};

pub(super) enum Notice {
    Host,
    Deleted,
    Settings,
    Master,
    Preview,
    Apply,
    Key,
    Generated,
    Removed,
    Backup(PathBuf),
    Verify,
    Example(PathBuf),
    Copied,
}
impl Notice {
    pub fn report(self, manager: &window::Manager, success: bool) {
        use Notice::*;
        if success && matches!(self, Preview | Verify | Apply) {
            return;
        }
        let (title, body) = if success {
            match &self {
                Preview | Verify | Apply => unreachable!(),
                Host => ("Host saved", "SSH host settings updated."),
                Deleted => ("Host deleted", "Removed from SSH Manager."),
                Settings => ("Settings saved", "Your preferences were updated."),
                Master => ("Master password updated", "Vault secrets re-encrypted."),
                Key => ("SSH key imported", "SSH identity registered."),
                Generated => ("SSH key generated", "Your key pair is ready."),
                Removed => ("SSH key removed", "Key files remain on disk."),
                Backup(_) => ("Backup exported", "Encrypted backup saved."),
                Example(_) => ("Example saved", "The file is ready to use."),
                Copied => ("Example copied", "Ready to paste."),
            }
        } else {
            match &self {
                Preview => (
                    "Import failed",
                    "Check the file format, version and selected import mode.",
                ),
                Verify => (
                    "Restore failed",
                    "Incorrect backup password or invalid backup.",
                ),
                Apply => (
                    "Import failed",
                    "Review the current vault and retry the import.",
                ),
                Key => ("Import failed", "Choose a valid private key."),
                Master => ("Password change failed", "Check both passwords."),
                Backup(_) | Example(_) => ("Export failed", "Check the folder and filename."),
                Host => ("Host not saved", "Check host and login details."),
                Settings => ("Settings not saved", "Check your preferences."),
                Generated => ("Key generation failed", "Check the name and permissions."),
                _ => ("Operation failed", "The change could not be saved."),
            }
        };
        let folder = match self {
            Backup(path) | Example(path) if success => path.parent().map(PathBuf::from),
            _ => None,
        };
        manager.feedback.send(
            title,
            body,
            if success { "success" } else { "error" },
            folder,
        );
    }
}

type Targets = Rc<RefCell<BTreeMap<u32, Option<PathBuf>>>>;
pub(super) struct Feedback {
    bus: Option<gio::DBusConnection>,
    targets: Targets,
    _signals: Vec<gio::SignalSubscription>,
}
impl Feedback {
    pub fn new(window: &gtk::ApplicationWindow) -> Self {
        let bus = window.application().and_then(|app| app.dbus_connection());
        let targets = Targets::default();
        let mut signals = vec![];
        if let Some(bus) = &bus {
            let active = targets.clone();
            let weak = window.downgrade();
            signals.push(bus.subscribe_to_signal(
                Some(NOTIF_BUS),
                Some(NOTIF_IFACE),
                None,
                Some(NOTIF_PATH),
                None,
                gio::DBusSignalFlags::NONE,
                move |s| match s.signal_name {
                    "NotificationClosed" => {
                        if let Some((id, _)) = s.parameters.get::<(u32, u32)>() {
                            active.borrow_mut().remove(&id);
                        }
                    }
                    "ActionInvoked" => {
                        let Some((id, key)) = s.parameters.get::<(u32, String)>() else {
                            return;
                        };
                        let Some(folder) = active.borrow_mut().remove(&id) else {
                            return;
                        };
                        if key == "default" {
                            if let Some(window) = weak.upgrade() {
                                window.unminimize();
                                window.present();
                            }
                        } else if key == "folder"
                            && let Some(folder) = folder
                        {
                            let uri = gio::File::for_path(folder).uri();
                            glib::spawn_future_local(async move {
                                let _ = gio::AppInfo::launch_default_for_uri_future(
                                    &uri,
                                    gio::AppLaunchContext::NONE,
                                )
                                .await;
                            });
                        }
                    }
                    _ => {}
                },
            ));
            let active = targets.clone();
            signals.push(bus.subscribe_to_signal(
                Some("org.freedesktop.DBus"),
                Some("org.freedesktop.DBus"),
                Some("NameOwnerChanged"),
                Some("/org/freedesktop/DBus"),
                Some(NOTIF_BUS),
                gio::DBusSignalFlags::NONE,
                move |_| active.borrow_mut().clear(),
            ));
        }
        Self {
            bus,
            targets,
            _signals: signals,
        }
    }
    pub fn connection_failed(&self) {
        self.error("Connection failed", "Could not reach or sign in.");
    }
    pub fn error(&self, title: &'static str, body: &'static str) {
        self.send(title, body, "error", None);
    }
    pub fn send(
        &self,
        title: &'static str,
        body: &str,
        category: &'static str,
        folder: Option<PathBuf>,
    ) {
        let Some(bus) = self.bus.clone() else { return };
        let targets = self.targets.clone();
        let mut actions = vec!["default", "Open Application"];
        if folder.is_some() {
            actions.extend(["folder", "Open Folder"]);
        }
        let hints = std::collections::HashMap::from([
            ("desktop-entry", APP_ID.to_variant()),
            ("app-id", APP_ID.to_variant()),
            ("category", category.to_variant()),
            ("urgency", 1u8.to_variant()),
        ]);
        let args = (
            "SSH Manager",
            0u32,
            crate::icons::symbolic("terminal"),
            title,
            body,
            actions,
            hints,
            -1i32,
        )
            .to_variant();
        glib::spawn_future_local(async move {
            if let Ok(reply) = bus
                .call_future(
                    Some(NOTIF_BUS),
                    NOTIF_PATH,
                    NOTIF_IFACE,
                    "Notify",
                    Some(&args),
                    None,
                    gio::DBusCallFlags::NO_AUTO_START,
                    2000,
                )
                .await
                && let Some((id,)) = reply.get::<(u32,)>()
            {
                let mut map = targets.borrow_mut();
                if map.len() >= 256 {
                    map.pop_first();
                }
                map.insert(id, folder);
            }
        });
    }
}
