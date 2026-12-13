use super::*;
use sha2::{Digest, Sha256};
use std::{collections::VecDeque, rc::Rc};

fn ledger() -> PathBuf {
    runtime::state()
        .unwrap_or_else(|_| root())
        .join("delivered-reminders.json")
}
pub(super) fn load() -> RefCell<VecDeque<String>> {
    RefCell::new(
        std::fs::read(ledger())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default(),
    )
}

#[derive(Default)]
struct Power {
    battery: Option<bool>,
    low: Option<bool>,
}
impl Power {
    fn update(&mut self, on_battery: bool, percent: f64) -> Option<&'static str> {
        let connected = self.battery.replace(on_battery) == Some(true) && !on_battery;
        let before = self.low;
        if percent <= 30. {
            self.low = Some(true)
        } else if percent >= 35. || before.is_none() {
            self.low = Some(false)
        }
        if connected {
            Some("charging")
        } else if on_battery && before == Some(false) && self.low == Some(true) {
            Some("battery-low")
        } else {
            None
        }
    }
}

const SERVICE: &str = "org.freedesktop.UPower";
const ROOT: &str = "/org/freedesktop/UPower";
const DISPLAY: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
const DEVICE: &str = "org.freedesktop.UPower.Device";
impl Sounds {
    // The sender supplies a stable event occurrence + reminder offset. Never
    // persist private notification text, and never infer identity from titles.
    pub fn duplicate_reminder(&self, p: &NotificationParam) -> bool {
        if classify(p) != "reminder" || p.id != 0 {
            return false;
        }
        let Some(key) = p.reminder_id.as_ref().filter(|s| !s.is_empty()) else {
            return false;
        };
        let hash: String = Sha256::digest(format!("{}\0{}", p.desktop_entry, key))
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let mut keys = self.reminders.borrow_mut();
        if keys.contains(&hash) {
            return true;
        }
        keys.push_back(hash);
        while keys.len() > 512 {
            keys.pop_front();
        }
        self.worker
            .record(serde_json::to_vec(&*keys).unwrap(), ledger());
        false
    }
    pub fn watch_power(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        gio::glib::spawn_future_local(async move {
            let Ok(bus) = gio::bus_get_future(gio::BusType::System).await else {
                return;
            };
            let Some(s) = weak.upgrade() else { return };
            let state = Rc::new(RefCell::new(Power::default()));
            let generation = Rc::new(Cell::new(0u64));
            let update = {
                let bus = bus.clone();
                move || {
                    let rev = generation.get().wrapping_add(1);
                    generation.set(rev);
                    let (generation, state, weak, bus) =
                        (generation.clone(), state.clone(), weak.clone(), bus.clone());
                    gio::glib::spawn_future_local(async move {
                        let Ok(Some((battery, pct))) = gio::spawn_blocking(move || {
                            let a = crate::bus::properties(&bus, SERVICE, ROOT, SERVICE).ok()?;
                            let b = crate::bus::properties(&bus, SERVICE, DISPLAY, DEVICE).ok()?;
                            if !b.lookup::<bool>("IsPresent").ok()?? {
                                return None;
                            }
                            Some((
                                a.lookup::<bool>("OnBattery").ok()??,
                                b.lookup::<f64>("Percentage").ok()??,
                            ))
                        })
                        .await
                        else {
                            return;
                        };
                        if generation.get() == rev
                            && let Some(event) = state.borrow_mut().update(battery, pct)
                            && let Some(s) = weak.upgrade()
                        {
                            s.play(event)
                        }
                    });
                }
            };
            for (path, interface) in [(ROOT, SERVICE), (DISPLAY, DEVICE)] {
                s.power.borrow_mut().push(crate::bus::watch_properties(
                    &bus,
                    Some(SERVICE),
                    path,
                    interface,
                    update.clone(),
                ));
            }
            update();
        });
    }
}
#[test]
fn battery_edges_have_hysteresis() {
    let mut p = Power::default();
    assert_eq!(p.update(false, 50.), None);
    assert_eq!(p.update(true, 40.), None);
    assert_eq!(p.update(true, 30.), Some("battery-low"));
    for n in [29., 30., 31., 29., 35.] {
        assert_eq!(p.update(true, n), None);
    }
    assert_eq!(p.update(true, 28.), Some("battery-low"));
    assert_eq!(p.update(false, 28.), Some("charging"));
    assert_eq!(p.update(false, 29.), None);
}
