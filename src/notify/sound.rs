//! Process-local notification preferences and bounded, nonblocking sound dispatch.
use gio::prelude::*;
mod audio;
mod events;
use super::model::{NotificationParam, Urgency};
use crate::{
    common::{Result, fail},
    workflows::runtime,
};
use gio::glib::variant::ToVariant;
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Instant,
};

pub const EVENTS: [(&str, &str, &str, &str); 13] = [
    (
        "notification",
        "Notification",
        "Soft Pop",
        "dialog-information",
    ),
    ("message", "Message", "Crystal", "message-new-instant"),
    ("volume", "Volume", "Bubble", "audio-volume-change"),
    ("reminder", "Calendar", "Gentle Bell", "alarm-clock-elapsed"),
    ("charging", "Charging", "Power Chime", "power-plug"),
    ("battery-low", "Low Battery", "Soft Warning", "battery-low"),
    ("screenshot", "Screenshot", "Shutter", "screen-capture"),
    ("success", "Success", "Success", "complete"),
    ("error", "Error", "Error", "dialog-error"),
    ("critical", "Critical", "Critical", "dialog-warning"),
    ("brightness", "Brightness", "Silent", ""),
    ("microphone", "Microphone", "Silent", ""),
    ("keyboard-backlight", "Keyboard Backlight", "Silent", ""),
];

pub fn event(key: &str) -> Option<usize> {
    EVENTS.iter().position(|e| e.0 == key)
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Preferences {
    pub enabled: bool,
    pub volume: u32,
    pub theme: String,
    pub overrides: BTreeMap<String, String>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            enabled: true,
            volume: 40,
            theme: "minimal".into(),
            overrides: BTreeMap::new(),
        }
    }
}

fn root() -> PathBuf {
    gio::glib::user_config_dir().join("arch/notifications")
}
fn config_file() -> PathBuf {
    root().join("sounds.json")
}
fn system_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let theme = gtk4::Settings::default()
        .and_then(|s| s.gtk_sound_theme_name())
        .map(|s| s.to_string())
        .unwrap_or_default();
    for name in [theme.as_str(), "freedesktop"] {
        if name.is_empty() || name.contains('/') {
            continue;
        }
        for base in std::iter::once(gio::glib::user_data_dir()).chain(gio::glib::system_data_dirs())
        {
            let dir = base.join("sounds").join(name).join("stereo");
            if dir.is_dir() && !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
    }
    dirs
}
#[derive(Clone, Debug)]
pub(super) enum Source {
    Theme(String),
    File(PathBuf),
    Named(String),
}

impl Preferences {
    fn source(&self, key: &str) -> Option<Source> {
        if !self.enabled || self.volume == 0 || self.theme == "silent" {
            return None;
        }
        if let Some(choice) = self.overrides.get(key) {
            return match choice.as_str() {
                "silent" => None,
                name if event(name).is_some_and(|i| i < 10) => Some(Source::Theme(name.into())),
                file if Path::new(file).is_absolute() => Some(Source::File(file.into())),
                _ => None,
            };
        }
        let i = event(key)?;
        if i >= 10 && self.theme != "custom" {
            return None;
        }
        Some(Source::Theme(key.into()))
    }
}

pub fn classify(p: &NotificationParam) -> &'static str {
    match p.sync_tag.as_deref() {
        Some("volume_notif") => return "volume",
        Some("microphone_notif") => return "microphone",
        Some("brightness_notif" | "screen_brightness") => return "brightness",
        Some("keyboard_brightness_notif" | "keyboard_brightness") => return "keyboard-backlight",
        _ => {}
    }
    if p.urgency == Urgency::Critical {
        return "critical";
    }
    match p.category.as_str() {
        "screenshot.saved" => "screenshot",
        "im.received" | "email.arrived" | "message" | "message.received" => "message",
        "calendar" | "calendar.reminder" | "alarm.calendar" | "reminder" => "reminder",
        "battery.low" => "battery-low",
        "power.connected" | "battery.charging" => "charging",
        "power.disconnected" | "battery.discharging" | "calendar.sync" => "silent",
        "success" => "success",
        "error" => "error",
        s if s.ends_with(".complete") => "success",
        s if s.ends_with(".error") => "error",
        _ => "notification",
    }
}
pub struct Sounds {
    power: RefCell<Vec<gio::SignalSubscription>>,
    reminders: RefCell<std::collections::VecDeque<String>>,
    pub prefs: RefCell<Preferences>,
    pub system: bool,
    worker: audio::Worker,
    last: RefCell<BTreeMap<&'static str, Instant>>,
    pub dnd: Cell<bool>,
    #[cfg(test)]
    pub requests: Cell<usize>,
}

impl Default for Sounds {
    fn default() -> Self {
        let mut prefs: Preferences = std::fs::read(config_file())
            .ok()
            .and_then(|s| serde_json::from_slice(&s).ok())
            .unwrap_or_default();
        prefs.volume = prefs.volume.min(100);
        let dirs = system_dirs();
        Self {
            power: Default::default(),
            reminders: events::load(),
            system: !dirs.is_empty(),
            worker: audio::Worker::new(dirs, prefs.clone()),
            prefs: RefCell::new(prefs),
            last: RefCell::default(),
            dnd: Cell::default(),
            #[cfg(test)]
            requests: Cell::default(),
        }
    }
}

impl Sounds {
    pub fn set(&self, update: impl FnOnce(&mut Preferences)) {
        let mut prefs = self.prefs.borrow_mut();
        update(&mut prefs);
        self.worker.configure(prefs.clone());
    }
    pub fn output_changed(&self) {
        self.worker.reconnect();
    }
    pub fn preview(&self, key: &str) {
        self.request(key, true, None, 0);
    }
    pub fn play(&self, key: &str) {
        self.request(key, false, None, 0);
    }
    pub fn notification(&self, p: &NotificationParam, replacement: bool, dnd: bool) {
        if p.suppress_sound
            || (replacement && !p.is_hardware_osd())
            || (dnd && p.urgency != Urgency::Critical)
        {
            return;
        }
        let mut key = classify(p);
        if key == "silent" {
            return;
        }
        let supplied = if let Some(file) = &p.sound_file {
            if file.is_empty() {
                return;
            }
            let Some(path) = gio::File::for_commandline_arg(file).path() else {
                return;
            };
            Some(Source::File(path))
        } else if let Some(name) = p.sound.as_deref() {
            if name.is_empty() || name == "silent" {
                return;
            }
            if let Some(i) = event(name) {
                key = EVENTS[i].0;
                None
            } else {
                Some(Source::Named(name.into()))
            }
        } else {
            None
        };
        self.request(key, false, supplied, p.id);
    }
    fn request(&self, key: &str, preview: bool, provided: Option<Source>, id: u32) {
        let Some(i) = event(key) else { return };
        let prefs = self.prefs.borrow();
        if !prefs.enabled
            || prefs.volume == 0
            || prefs.theme == "silent"
            || (!preview && self.dnd.get() && key != "critical")
        {
            return;
        }
        let Some(source) = provided.or_else(|| prefs.source(key)) else {
            if preview {
                self.worker.stop_preview();
            }
            return;
        };
        if !preview {
            let group = match key {
                "volume" => "volume",
                "notification" | "message" | "success" => "normal",
                _ => "",
            };
            if !group.is_empty() {
                let mut last = self.last.borrow_mut();
                if last.get(group).is_some_and(|t| {
                    t.elapsed().as_millis() < if group == "volume" { 100 } else { 150 }
                }) {
                    return;
                }
                last.insert(group, Instant::now());
            }
        }
        #[cfg(test)]
        {
            self.requests.set(self.requests.get() + 1);
            if std::env::var_os("ARCH_NOTIFICATION_FIXTURE").is_some() {
                return;
            }
        }
        self.worker.send(audio::Request {
            index: i,
            source,
            preview,
            id,
        });
    }

    pub fn command(&self, args: &[String]) -> Result<String> {
        let a: Vec<_> = args.iter().map(String::as_str).collect();
        match a.as_slice() {
            ["status"] => {}
            ["enable"] | ["disable"] => self.set(|p| p.enabled = a[0] == "enable"),
            ["reset"] => self.set(|p| *p = Preferences::default()),
            ["theme", t]
                if matches!(*t, "minimal" | "silent" | "custom")
                    || (*t == "system" && self.system) =>
            {
                self.set(|p| p.theme = (*t).into())
            }
            ["volume", v] => {
                let n = v.parse::<u32>()?;
                if n > 100 || n % 5 != 0 {
                    return fail("Volume must be 0–100 in steps of 5");
                }
                self.set(|p| p.volume = n)
            }
            ["preview", key] if event(key).is_some() => self.preview(key),
            ["list"] => {
                return Ok(format!(
                    "Themes: Minimal{} Custom Silent\n{}",
                    if self.system { " System" } else { "" },
                    EVENTS
                        .iter()
                        .map(|e| format!("{}\t{}", e.0, e.2))
                        .collect::<Vec<_>>()
                        .join("\n")
                ));
            }
            _ => return fail(HELP),
        }
        Ok(serde_json::to_string_pretty(&*self.prefs.borrow())?)
    }
}

const HELP: &str = "Usage: arch sound status | enable | disable | list | preview EVENT | volume 0..100 | theme minimal|system|custom|silent | reset";
pub fn cli(args: &[String]) -> Result<()> {
    if args.is_empty() || args == ["--help"] || args == ["-h"] {
        println!("{HELP}");
        return Ok(());
    }
    let bus = crate::bus::connect(gio::BusType::Session)?;
    let reply = crate::bus::call(
        &bus,
        super::dbus::CTRL_BUS,
        super::dbus::CTRL_PATH,
        super::dbus::CTRL_IFACE,
        "Sound",
        Some(&(args.to_vec(),).to_variant()),
    )?;
    println!("{}", reply.child_value(0).str().unwrap_or_default());
    Ok(())
}

#[test]
fn overrides_preserve_the_theme_and_respect_silence() {
    let mut p = Preferences::default();
    for (i, (key, ..)) in EVENTS.iter().enumerate() {
        assert_eq!(p.source(key).is_some(), i < 10);
    }
    p.overrides.insert("volume".into(), "silent".into());
    p.overrides.insert("brightness".into(), "message".into());
    p.overrides
        .insert("error".into(), "/tmp/example.ogg".into());
    let restored: Preferences = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
    assert_eq!(restored, p);
    assert!(p.source("volume").is_none());
    assert!(matches!(p.source("brightness"),Some(Source::Theme(k)) if k=="message"));
    assert!(matches!(p.source("error"), Some(Source::File(_))));
    p.theme = "silent".into();
    assert!(EVENTS.iter().all(|e| p.source(e.0).is_none()));
}
