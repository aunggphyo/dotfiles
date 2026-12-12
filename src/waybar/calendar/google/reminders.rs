use super::*;
use gio::glib::{self, variant::ToVariant};
use std::{cell::RefCell, collections::HashMap, rc::Rc};
const BUS: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
pub struct Reminders {
    file: PathBuf,
    sent: Value,
    links: Rc<RefCell<HashMap<u32, String>>>,
    bus: Option<gio::DBusConnection>,
    _subscription: Option<gio::SignalSubscription>,
}
impl Reminders {
    pub fn new(file: &Path) -> Self {
        let links = Rc::new(RefCell::new(HashMap::<u32, String>::new()));
        let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok();
        let active = links.clone();
        let subscription = bus.as_ref().map(|b| {
            b.subscribe_to_signal(
                Some(BUS),
                Some(BUS),
                None,
                Some(PATH),
                None,
                gio::DBusSignalFlags::NONE,
                move |signal| {
                    if !matches!(signal.signal_name, "ActionInvoked" | "NotificationClosed") {
                        return;
                    }
                    let id = signal.parameters.child_get::<u32>(0);
                    if let Some(url) = active.borrow_mut().remove(&id)
                        && signal.signal_name == "ActionInvoked"
                        && api::safe_link(&url)
                    {
                        thread::spawn(move || {
                            let _ = auth::open(&url);
                        });
                    }
                },
            )
        });
        Self {
            file: file.into(),
            sent: load(file),
            links,
            bus,
            _subscription: subscription,
        }
    }
    pub fn clear(&mut self) {
        self.sent = Value::Null;
        self.links.borrow_mut().clear();
        let _ = fs::remove_file(&self.file);
    }
    pub fn tick(&mut self, alarms: &Value) {
        let context = glib::MainContext::default();
        while context.pending() {
            context.iteration(false);
        }
        let now = chrono::Utc::now().timestamp();
        let Some(bus) = &self.bus else { return };
        let Some(alarms) = alarms.as_array() else {
            return;
        };
        let first = alarms.partition_point(|a| a["due"].as_i64().unwrap_or_default() <= now - 120);
        for a in &alarms[first..] {
            let due = a["due"].as_i64().unwrap_or_default();
            if due > now {
                break;
            }
            let key = s(&a["key"]);
            if !(0..120).contains(&(now - due)) || self.sent.get(key).is_some() {
                continue;
            }
            let row = &a["row"];
            let url = s(&row["url"]);
            let actions = if url.is_empty() {
                vec![]
            } else {
                vec!["default", "Open Google Calendar"]
            };
            let hints = HashMap::from([("transient", true.to_variant())]);
            let args = (
                "Arch Calendar",
                0u32,
                "x-office-calendar",
                s(&row["title"]),
                s(&row["time"]),
                actions,
                hints,
                -1i32,
            )
                .to_variant();
            if let Ok(response) = bus.call_sync(
                Some(BUS),
                PATH,
                BUS,
                "Notify",
                Some(&args),
                None,
                gio::DBusCallFlags::NONE,
                1500,
                gio::Cancellable::NONE,
            ) {
                let id = response.child_get::<u32>(0);
                self.links.borrow_mut().insert(id, url.into());
                self.sent[key] = json!(due);
                self.sent
                    .as_object_mut()
                    .unwrap()
                    .retain(|_, v| v.as_i64().unwrap_or(0) > now - 86400);
                let _ = save(&self.file, &self.sent);
            }
        }
    }
}
