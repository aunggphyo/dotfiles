//! Notification state, configuration, D-Bus payload parsing, and Waybar status formatting.
use crate::common::{Result, home};
use gio::glib::{self, Variant, VariantDict};
use gtk4::pango;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    env, fs,
    path::PathBuf,
};

pub const REASON_EXPIRED: u32 = 1;
pub const REASON_DISMISSED: u32 = 2;
pub const REASON_CLOSED_BY_CALL: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Urgency {
    Low = 0,
    Normal = 1,
    Critical = 2,
}

impl Urgency {
    pub fn from_raw(value: u32) -> Self {
        match value {
            0 => Self::Low,
            2 => Self::Critical,
            _ => Self::Normal,
        }
    }

    pub fn css_class(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Normal => "normal",
            Self::Critical => "critical",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PositionX {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PositionY {
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceLayer {
    Top,
    Overlay,
}

#[derive(Debug, Clone)]
pub struct NotifyConfig {
    pub position_x: PositionX,
    pub position_y: PositionY,
    pub layer: SurfaceLayer,
    pub control_center_layer: SurfaceLayer,
    pub control_center_width: i32,
    pub control_center_height: i32,
    pub notification_window_width: i32,
    pub timeout: u32,
    pub timeout_low: u32,
    pub timeout_critical: u32,
    pub hide_on_clear: bool,
    pub hide_on_action: bool,
    pub image_always_visible: bool,
    pub body_image_width: i32,
    pub body_image_height: i32,
    pub title_text: String,
    pub clear_button_text: String,
    pub dnd_text: String,
    pub mpris_image_size: i32,
    pub volume_label: String,
    pub mic_label: String,
    pub backlight_label: String,
}

impl Default for NotifyConfig {
    fn default() -> Self {
        Self {
            position_x: PositionX::Right,
            position_y: PositionY::Top,
            layer: SurfaceLayer::Overlay,
            control_center_layer: SurfaceLayer::Top,
            control_center_width: 350,
            control_center_height: i32::MAX,
            notification_window_width: 340,
            timeout: 3,
            timeout_low: 3,
            timeout_critical: 0,
            hide_on_clear: false,
            hide_on_action: true,
            image_always_visible: true,
            body_image_width: 100,
            body_image_height: 100,
            title_text: "Notifications".into(),
            clear_button_text: crate::icons::glyph("trash").into(),
            dnd_text: "Do Not Disturb".into(),
            mpris_image_size: 44,
            volume_label: crate::icons::glyph("volume-2").into(),
            mic_label: crate::icons::glyph("mic").into(),
            backlight_label: crate::icons::glyph("sun-dim").into(),
        }
    }
}

fn config_dir() -> Option<PathBuf> {
    if let Some(dir) = env::var_os("XDG_CONFIG_HOME").filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    home().ok().map(|h| h.join(".config"))
}

impl NotifyConfig {
    pub fn load() -> Self {
        let Some(cfg_dir) = config_dir() else {
            return Self::default();
        };
        let path = crate::common::notification_file(&cfg_dir, "config.json");
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        Self::from_json(&raw).unwrap_or_default()
    }

    pub fn from_json(raw: &str) -> Result<Self> {
        let v: Value = serde_json::from_str(raw)?;
        let mut cfg = Self::default();
        if let Some(s) = v.get("positionX").and_then(Value::as_str) {
            cfg.position_x = match s {
                "left" => PositionX::Left,
                "right" => PositionX::Right,
                _ => PositionX::Center,
            };
        }
        if let Some(s) = v.get("positionY").and_then(Value::as_str) {
            cfg.position_y = match s {
                "bottom" => PositionY::Bottom,
                _ => PositionY::Top,
            };
        }
        if let Some(s) = v.get("layer").and_then(Value::as_str) {
            cfg.layer = if s == "top" {
                SurfaceLayer::Top
            } else {
                SurfaceLayer::Overlay
            };
        }
        if let Some(s) = v.get("control-center-layer").and_then(Value::as_str) {
            cfg.control_center_layer = if s == "overlay" {
                SurfaceLayer::Overlay
            } else {
                SurfaceLayer::Top
            };
        }
        let int = |k: &str, d: i32| v.get(k).and_then(Value::as_i64).map_or(d, |n| n as i32);
        let uint = |k: &str, d: u32| v.get(k).and_then(Value::as_u64).map_or(d, |n| n as u32);
        let flag = |k: &str, d: bool| v.get(k).and_then(Value::as_bool).unwrap_or(d);

        cfg.control_center_width = int("control-center-width", cfg.control_center_width).max(280);
        cfg.control_center_height =
            int("control-center-height", cfg.control_center_height).max(240);
        cfg.notification_window_width =
            int("notification-window-width", cfg.notification_window_width).max(240);
        cfg.timeout = uint("timeout", cfg.timeout);
        cfg.timeout_low = uint("timeout-low", cfg.timeout_low);
        cfg.timeout_critical = uint("timeout-critical", cfg.timeout_critical);
        cfg.hide_on_clear = flag("hide-on-clear", cfg.hide_on_clear);
        cfg.hide_on_action = flag("hide-on-action", cfg.hide_on_action);
        cfg.body_image_width = int("notification-body-image-width", cfg.body_image_width).max(32);
        cfg.body_image_height =
            int("notification-body-image-height", cfg.body_image_height).max(32);
        if let Some(s) = v.get("image-visibility").and_then(Value::as_str) {
            cfg.image_always_visible = s != "never";
        }
        if let Some(wc) = v.get("widget-config") {
            if let Some(t) = wc.get("title") {
                if let Some(s) = t.get("text").and_then(Value::as_str) {
                    cfg.title_text = s.into();
                }
                if let Some(s) = t.get("button-text").and_then(Value::as_str) {
                    cfg.clear_button_text = s.into();
                }
            }
            if let Some(s) = wc
                .get("dnd")
                .and_then(|d| d.get("text"))
                .and_then(Value::as_str)
            {
                cfg.dnd_text = s.into();
            }
            if let Some(n) = wc
                .get("mpris")
                .and_then(|m| m.get("image-size"))
                .and_then(Value::as_i64)
            {
                cfg.mpris_image_size = (n as i32).max(24);
            }
            if let Some(s) = wc
                .get("volume")
                .and_then(|w| w.get("label"))
                .and_then(Value::as_str)
            {
                cfg.volume_label = s.into();
            }
            if let Some(s) = wc
                .get("microphone")
                .and_then(|w| w.get("label"))
                .and_then(Value::as_str)
            {
                cfg.mic_label = s.into();
            }
            if let Some(s) = wc
                .get("backlight")
                .and_then(|w| w.get("label"))
                .and_then(Value::as_str)
            {
                cfg.backlight_label = s.into();
            }
        }
        Ok(cfg)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationAction {
    pub id: String,
    pub label: String,
}

impl NotificationAction {
    pub fn opens_application(&self) -> bool {
        // Bare "Open" can refer to a screenshot, document or URL.
        matches!(
            self.label.trim().to_ascii_lowercase().as_str(),
            "open application" | "open app"
        ) || matches!(
            self.id.to_ascii_lowercase().as_str(),
            "open-app"
                | "open_app"
                | "openapp"
                | "open-application"
                | "open_application"
                | "openapplication"
        )
    }
}

#[derive(Debug, Clone)]
pub struct RawImageData {
    pub width: i32,
    pub height: i32,
    pub rowstride: i32,
    pub has_alpha: bool,
    pub bits_per_sample: i32,
    pub data: glib::Bytes,
}

#[derive(Debug, Clone)]
pub struct NotificationParam {
    pub id: u32,
    pub app_name: String,
    pub app_icon: String,
    pub summary: String,
    pub body: String,
    pub inline_image: Option<String>,
    pub has_default_action: bool,
    pub resident: bool,
    pub actions: Vec<NotificationAction>,
    pub urgency: Urgency,
    pub category: String,
    pub desktop_entry: String,
    pub sender: String,
    pub app_id: String,
    pub activation_token: Option<String>,
    pub screenshot_path: Option<String>,
    pub sound: Option<String>,
    pub reminder_id: Option<String>,
    pub sound_file: Option<String>,
    pub suppress_sound: bool,
    pub sync_tag: Option<String>,
    pub bypass_dnd: bool,
    pub transient: bool,
    pub progress: Option<i32>,
    pub muted: bool,
    pub image_path: Option<String>,
    pub image_data: Option<RawImageData>,
    pub action_icons: bool,
    pub expire_timeout: i32,
}

impl NotificationParam {
    pub fn from_dbus_args(args: &Variant) -> Option<Self> {
        let app_name: String = args.child_value(0).get()?;
        let replaces_id: u32 = args.child_value(1).get()?;
        let app_icon: String = args.child_value(2).get()?;
        let summary: String = args.child_value(3).get()?;
        let raw_body: String = args.child_value(4).get()?;
        let raw_actions: Vec<String> = args.child_value(5).get().unwrap_or_default();
        let hints_variant = args.child_value(6);
        let hints = VariantDict::new(Some(&hints_variant));
        let expire_timeout: i32 = args.child_value(7).get().unwrap_or(-1);

        let mut has_default_action = false;
        let mut actions = Vec::new();
        for [id, label] in raw_actions.as_chunks::<2>().0 {
            if id == "default" {
                has_default_action = true;
            } else if id != "inline-reply" && !id.is_empty() {
                actions.push(NotificationAction {
                    id: id.clone(),
                    label: if label.is_empty() {
                        id.clone()
                    } else {
                        label.clone()
                    },
                });
            }
        }

        let urgency = hint_int(&hints, "urgency")
            .map(|v| Urgency::from_raw(v.max(0) as u32))
            .unwrap_or(Urgency::Normal);
        let category = hint_str(&hints, "category").unwrap_or_default();
        let desktop_entry = hint_str(&hints, "desktop-entry").unwrap_or_default();
        let sync_tag = hint_str(&hints, "x-canonical-private-synchronous")
            .or_else(|| hint_str(&hints, "synchronous"))
            .filter(|s| !s.is_empty());
        let bypass_dnd = hint_bool(&hints, "nox-bypass-dnd")
            || hint_bool(&hints, "SWAYNC_BYPASS_DND")
            || urgency == Urgency::Critical;
        let transient = hint_bool(&hints, "transient");
        let action_icons = hint_bool(&hints, "action-icons");
        let progress = hint_int(&hints, "value").filter(|&v| v >= 0);
        let image_path = hint_str(&hints, "image-path")
            .or_else(|| hint_str(&hints, "image_path"))
            .filter(|s| !s.is_empty());
        let image_data = hint_image(&hints, "image-data")
            .or_else(|| hint_image(&hints, "image_data"))
            .or_else(|| hint_image(&hints, "icon_data"));

        let (body, inline_image) = extract_inline_image(&raw_body);

        Some(Self {
            id: replaces_id,
            app_name,
            app_icon,
            summary,
            body,
            inline_image,
            has_default_action,
            resident: hint_bool(&hints, "resident"),
            actions,
            urgency,
            category: category.clone(),
            desktop_entry,
            sender: String::new(),
            app_id: hint_str(&hints, "app-id")
                .or_else(|| hint_str(&hints, "application-id"))
                .or_else(|| hint_str(&hints, "wayland-app-id"))
                .unwrap_or_default(),
            activation_token: hint_str(&hints, "activation-token")
                .or_else(|| hint_str(&hints, "x-activation-token")),
            screenshot_path: hint_str(&hints, "x-arch-screenshot-path")
                .filter(|_| category == "screenshot.saved"),
            sound: hint_str(&hints, "x-arch-sound").or_else(|| hint_str(&hints, "sound-name")),
            reminder_id: hint_str(&hints, "x-arch-reminder-id"),
            sound_file: hint_str(&hints, "sound-file"),
            suppress_sound: hint_bool(&hints, "suppress-sound"),
            sync_tag,
            bypass_dnd,
            transient,
            progress,
            muted: hint_bool(&hints, "nox-muted") || raw_body.trim() == "Muted",
            image_path,
            image_data,
            action_icons,
            expire_timeout,
        })
    }

    pub(super) fn is_browser(&self) -> bool {
        [&self.desktop_entry, &self.app_id, &self.app_name]
            .into_iter()
            .filter(|id| !id.is_empty())
            .any(|id| {
                let id = id.to_ascii_lowercase();
                let id = id.strip_suffix(".desktop").unwrap_or(&id);
                matches!(
                    id,
                    "google chrome"
                        | "chrome"
                        | "google-chrome"
                        | "google-chrome-stable"
                        | "google-chrome-beta"
                        | "google-chrome-unstable"
                        | "com.google.chrome"
                        | "chromium"
                        | "chromium-browser"
                        | "org.chromium.chromium"
                        | "firefox"
                        | "firefox-esr"
                        | "org.mozilla.firefox"
                        | "mozilla firefox"
                        | "brave"
                        | "brave browser"
                        | "brave-browser"
                        | "com.brave.browser"
                        | "microsoft edge"
                        | "microsoft-edge"
                        | "com.microsoft.edge"
                        | "vivaldi"
                        | "vivaldi-stable"
                        | "com.vivaldi.vivaldi"
                        | "opera"
                        | "com.opera.opera"
                        | "zen"
                        | "zen browser"
                        | "zen-browser"
                        | "app.zen_browser.zen"
                        | "librewolf"
                        | "io.gitlab.librewolf-community"
                )
            })
    }

    // Browsers can mark persistent web notifications critical just to prevent expiry.
    pub(super) fn critical_during_dnd(&self) -> bool {
        self.urgency == Urgency::Critical && !self.is_browser()
    }

    fn visible_during_dnd(&self) -> bool {
        self.is_hardware_osd() || self.critical_during_dnd()
    }

    pub fn is_hardware_osd(&self) -> bool {
        matches!(
            self.sync_tag.as_deref(),
            Some(
                "volume_notif"
                    | "microphone_notif"
                    | "brightness_notif"
                    | "keyboard_brightness_notif"
                    | "screen_brightness"
                    | "keyboard_brightness"
            )
        )
    }

    pub fn visible_body(&self) -> Option<&str> {
        let trimmed = self.body.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(pct) = self.progress
            && trimmed
                .strip_suffix('%')
                .and_then(|n| n.trim_end().parse::<i32>().ok())
                == Some(pct)
        {
            return None;
        }
        Some(trimmed)
    }

    pub fn semantic_class(&self) -> Option<&'static str> {
        let cat = self.category.as_str();
        if cat == "success" || cat.ends_with(".complete") {
            Some("success")
        } else if cat == "error" || cat.ends_with(".error") || self.urgency == Urgency::Critical {
            Some("error")
        } else if cat == "warning" || cat == "battery.low" {
            Some("warning")
        } else {
            None
        }
    }

    pub fn fallback_icon(&self) -> &'static str {
        let cat = self.category.as_str();
        if let Some(tag) = self.sync_tag.as_deref() {
            match tag {
                "volume_notif" => {
                    return match self.progress {
                        _ if self.muted => "audio-volume-muted-symbolic",
                        Some(0) => "volume",
                        Some(v) if v < 34 => "audio-volume-low-symbolic",
                        Some(v) if v < 67 => "audio-volume-medium-symbolic",
                        _ => "audio-volume-high-symbolic",
                    };
                }
                "microphone_notif" => {
                    return if self.muted {
                        "microphone-sensitivity-muted-symbolic"
                    } else {
                        "audio-input-microphone-symbolic"
                    };
                }
                "brightness_notif"
                | "keyboard_brightness_notif"
                | "screen_brightness"
                | "keyboard_brightness" => {
                    return "display-brightness-symbolic";
                }
                _ => {}
            }
        }
        match cat {
            "network" | "network.connected" => "network-wireless-symbolic",
            "network.disconnected" | "network.disabled" => "network-wireless-offline-symbolic",
            "network.error" => "network-error-symbolic",
            "bluetooth" | "bluetooth.connected" => "bluetooth-active-symbolic",
            "bluetooth.disconnected" | "bluetooth.disabled" => "bluetooth-disabled-symbolic",
            "bluetooth.error" => "dialog-warning-symbolic",
            "battery" | "battery.low" => "battery-level-20-symbolic",
            "transfer" | "transfer.complete" | "transfer.error" => "folder-download-symbolic",
            "device.added" | "device.removed" => "drive-removable-media-symbolic",
            "screenshot" | "recording" => "camera-photo-symbolic",
            "ssh" => "network-server-symbolic",
            "vpn" => "network-vpn-symbolic",
            "clipboard" => "edit-paste-symbolic",
            "success" => "emblem-ok-symbolic",
            "error" => "dialog-error-symbolic",
            "warning" => "dialog-warning-symbolic",
            _ if self.urgency == Urgency::Critical => "dialog-warning-symbolic",
            _ => "dialog-information-symbolic",
        }
    }
}

pub fn recognized_action_icon(label: &str) -> Option<&'static str> {
    match label.trim().to_ascii_lowercase().as_str() {
        "open" => Some("external-link-symbolic"),
        "open folder" => Some("folder-open-symbolic"),
        "copy" => Some("edit-copy-symbolic"),
        "delete" => Some("user-trash-symbolic"),
        "pause" => Some("media-playback-pause-symbolic"),
        "resume" => Some("media-playback-start-symbolic"),
        "cancel" => Some("process-stop-symbolic"),
        "retry" => Some("view-refresh-symbolic"),
        "dismiss" => Some("window-close-symbolic"),
        _ => None,
    }
}

pub fn extract_inline_image(body: &str) -> (String, Option<String>) {
    let Some(start) = body.find("<img") else {
        return (body.to_owned(), None);
    };
    let Some(rel_end) = body[start..].find('>') else {
        return (body.to_owned(), None);
    };
    let end = start + rel_end + 1;
    let tag = &body[start..end];
    let src = extract_attr(tag, "src").map(|s| s.to_owned());
    let cleaned = format!("{}{}", &body[..start], &body[end..])
        .trim()
        .to_owned();
    (cleaned, src)
}

fn extract_attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let needle = format!("{name}=");
    let pos = tag.find(&needle)?;
    let rest = tag[pos + needle.len()..].trim_start();
    let quote = rest.bytes().next()?;
    if quote == b'"' || quote == b'\'' {
        let inner = &rest[1..];
        let close = inner.find(quote as char)?;
        Some(&inner[..close])
    } else {
        None
    }
}

pub fn safe_pango_markup(text: &str) -> String {
    if glib::markup_escape_text(text).is_empty() && !text.is_empty() {
        return String::new();
    }
    if pango::parse_markup(text, '\0').is_ok() {
        text.to_owned()
    } else {
        glib::markup_escape_text(text).to_string()
    }
}

fn hint_str(hints: &VariantDict, key: &str) -> Option<String> {
    hints.lookup_value(key, None)?.get::<String>()
}

fn hint_bool(hints: &VariantDict, key: &str) -> bool {
    let Some(val) = hints.lookup_value(key, None) else {
        return false;
    };
    val.get::<bool>()
        .or_else(|| val.get::<i32>().map(|n| n != 0))
        .or_else(|| val.get::<u32>().map(|n| n != 0))
        .or_else(|| val.get::<u8>().map(|n| n != 0))
        .unwrap_or(false)
}

fn hint_int(hints: &VariantDict, key: &str) -> Option<i32> {
    let val = hints.lookup_value(key, None)?;
    val.get::<i32>()
        .or_else(|| val.get::<u32>().map(|n| n as i32))
        .or_else(|| val.get::<u8>().map(i32::from))
        .or_else(|| val.get::<i64>().map(|n| n as i32))
        .or_else(|| val.get::<f64>().map(|n| n.round() as i32))
}

fn hint_image(hints: &VariantDict, key: &str) -> Option<RawImageData> {
    let val = hints.lookup_value(key, None)?;
    if val.type_().as_str() != "(iiibiiay)" {
        return None;
    }
    let width: i32 = val.child_value(0).get()?;
    let height: i32 = val.child_value(1).get()?;
    let rowstride: i32 = val.child_value(2).get()?;
    let has_alpha: bool = val.child_value(3).get()?;
    let bits_per_sample: i32 = val.child_value(4).get()?;
    // Vec<u8>::from_variant constructs one GVariant per byte on the main
    // thread. Keep the immutable ay buffer alive through async scaling instead.
    let pixels = val.child_value(6);
    let data = pixels.data_as_bytes();
    let channels = if has_alpha { 4 } else { 3 };
    let required = width.checked_mul(channels).and_then(|row| {
        if width <= 0 || height <= 0 || rowstride < row || bits_per_sample != 8 {
            None
        } else {
            rowstride.checked_mul(height - 1)?.checked_add(row)
        }
    });
    if required.is_none_or(|n| n <= 0 || data.len() < n as usize) {
        return None;
    }
    Some(RawImageData {
        width,
        height,
        rowstride,
        has_alpha,
        bits_per_sample,
        data,
    })
}

#[derive(Debug, Clone)]
pub struct UpsertResult {
    pub replaced: bool,
    pub id: u32,
    pub show_popup: bool,
    pub timeout_secs: Option<u32>,
}

pub struct NotificationStore {
    next_id: u32,
    pub dnd: bool,
    pub panel_open: bool,
    pub inhibitors: HashSet<String>,
    pub history: Vec<NotificationParam>,
    transient_popups: HashMap<u32, NotificationParam>,
    sync_ids: HashMap<String, u32>,
    config: NotifyConfig,
}

impl NotificationStore {
    pub fn new(config: NotifyConfig) -> Self {
        Self {
            next_id: 1,
            dnd: false,
            panel_open: false,
            inhibitors: HashSet::new(),
            history: Vec::new(),
            transient_popups: HashMap::new(),
            sync_ids: HashMap::new(),
            config,
        }
    }

    pub fn update_config(&mut self, config: NotifyConfig) {
        self.config = config;
    }

    pub fn config(&self) -> &NotifyConfig {
        &self.config
    }

    pub(super) fn alloc_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        id
    }

    pub fn upsert(&mut self, mut param: NotificationParam) -> UpsertResult {
        param.transient |= param.is_hardware_osd();
        let id = if param.id != 0
            && (self.transient_popups.contains_key(&param.id)
                || self.history.iter().any(|n| n.id == param.id))
        {
            param.id
        } else if let Some(id) = param
            .sync_tag
            .as_ref()
            .and_then(|tag| self.sync_ids.get(tag))
        {
            *id
        } else {
            self.alloc_id()
        };
        let replaced = self.get(id).is_some();
        param.id = id;
        // App bypass hints alone cannot override explicit DND.
        let show_popup = !self.panel_open
            && (!self.dnd || param.visible_during_dnd())
            && (self.inhibitors.is_empty() || param.bypass_dnd);
        let transient = param.transient;
        self.sync_ids
            .retain(|tag, old| *old != id || Some(tag) == param.sync_tag.as_ref());
        if let Some(tag) = &param.sync_tag
            && (!transient || show_popup)
        {
            self.sync_ids.insert(tag.clone(), id);
        }
        if transient {
            if let Some(i) = self.history.iter().position(|n| n.id == id) {
                self.history.remove(i);
            }
            if show_popup {
                self.transient_popups.insert(id, param.clone());
            } else {
                self.remove(id);
            }
        } else {
            self.transient_popups.remove(&id);
            if let Some(slot) = self.history.iter_mut().find(|n| n.id == id) {
                *slot = param.clone();
            } else {
                self.history.insert(0, param.clone());
            }
        }

        let timeout_secs = if param.is_hardware_osd() {
            Some(1)
        } else if param.urgency == Urgency::Critical || param.expire_timeout == 0 {
            None
        } else if matches!(param.semantic_class(), Some("error" | "warning"))
            || param.category.ends_with(".warning")
        {
            Some(5)
        } else if param.reminder_id.is_some()
            || matches!(
                param.category.as_str(),
                "calendar" | "calendar.reminder" | "alarm.calendar" | "reminder"
            )
        {
            Some(4)
        } else if param.screenshot_path.is_some()
            || param.semantic_class() == Some("success")
            || matches!(
                param.category.as_str(),
                "screenshot" | "screenshot.saved" | "power.connected" | "battery.charging"
            )
        {
            Some(2)
        } else {
            let secs = match param.urgency {
                Urgency::Low => self.config.timeout_low,
                Urgency::Normal => self.config.timeout,
                Urgency::Critical => self.config.timeout_critical,
            };
            (secs > 0).then_some(secs)
        };

        UpsertResult {
            replaced,
            id,
            show_popup,
            timeout_secs,
        }
    }

    /// Expire a popup after its timeout without deleting persistent history items.
    pub fn expire_popup(&mut self, id: u32) -> Option<u32> {
        if self.transient_popups.remove(&id).is_some() {
            self.sync_ids.retain(|_, value| *value != id);
            Some(REASON_EXPIRED)
        } else {
            None
        }
    }

    pub fn close(&mut self, id: u32) -> bool {
        self.remove(id)
    }

    pub fn dnd_suppressed_ids(&self) -> Vec<u32> {
        self.history
            .iter()
            .chain(self.transient_popups.values())
            .filter(|p| !p.visible_during_dnd())
            .map(|p| p.id)
            .collect()
    }

    pub fn dismiss_transient_popups(&mut self) -> Vec<u32> {
        self.sync_ids
            .retain(|_, id| !self.transient_popups.contains_key(id));
        self.transient_popups.drain().map(|(id, _)| id).collect()
    }

    pub fn close_all(&mut self) -> Vec<u32> {
        let ids = self
            .history
            .iter()
            .map(|n| n.id)
            .chain(self.transient_popups.drain().map(|(id, _)| id))
            .collect();
        self.history.clear();
        self.sync_ids.clear();
        ids
    }

    pub fn clear_history(&mut self) -> Vec<u32> {
        let ids = self
            .history
            .drain(..)
            .map(|notification| notification.id)
            .collect();
        self.sync_ids
            .retain(|_, id| self.transient_popups.contains_key(id));
        ids
    }

    pub fn get(&self, id: u32) -> Option<&NotificationParam> {
        self.history
            .iter()
            .find(|n| n.id == id)
            .or_else(|| self.transient_popups.get(&id))
    }

    #[cfg(test)]
    pub fn find(&self, id: u32) -> Option<&NotificationParam> {
        self.history.iter().find(|n| n.id == id)
    }

    fn remove(&mut self, id: u32) -> bool {
        let before = self.history.len();
        self.history.retain(|n| n.id != id);
        self.sync_ids.retain(|_, v| *v != id);
        self.transient_popups.remove(&id).is_some() || self.history.len() != before
    }

    pub fn count(&self) -> usize {
        self.history.len()
    }

    pub fn status_json(&self) -> String {
        let count = self.history.len();
        let inhibited = !self.inhibitors.is_empty();
        let state = match (self.dnd, inhibited, count > 0) {
            (true, true, true) => "dnd-inhibited-notification",
            (true, true, false) => "dnd-inhibited-none",
            (true, false, true) => "dnd-notification",
            (true, false, false) => "dnd-none",
            (false, true, true) => "inhibited-notification",
            (false, true, false) => "inhibited-none",
            (false, false, true) => "notification",
            (false, false, false) => "none",
        };
        json!({
            "text": count.to_string(),
            "alt": state,
            "tooltip": "",
            "class": state,
        })
        .to_string()
    }
}

pub fn css_path() -> Option<PathBuf> {
    if let Some(dir) = config_dir() {
        let p = crate::common::notification_file(&dir, "style.css");
        if p.is_file() {
            return Some(p);
        }
    }
    let repo_css = crate::common::repo().join(".config/arch/notifications/style.css");
    repo_css.is_file().then_some(repo_css)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_hints_share_the_serialized_byte_array_and_reject_short_rows() {
        use gio::glib::variant::ToVariant;
        let hints = VariantDict::new(None);
        let pixels = glib::Variant::array_from_fixed_array(&[10u8, 20, 30, 40, 50, 60, 70, 80]);
        let image = |stride: i32| {
            glib::Variant::tuple_from_iter([
                1i32.to_variant(),
                2i32.to_variant(),
                stride.to_variant(),
                true.to_variant(),
                8i32.to_variant(),
                4i32.to_variant(),
                pixels.clone(),
            ])
        };
        hints.insert_value("image-data", &image(4));
        let raw = hint_image(&hints, "image-data").unwrap();
        assert_eq!(raw.data.as_ref().as_ptr(), pixels.data().as_ptr());
        assert_eq!(raw.data.len(), 8);
        hints.insert_value("image-data", &image(5));
        assert!(hint_image(&hints, "image-data").is_none());
        hints.insert_value("image-data", &image(3));
        assert!(hint_image(&hints, "image-data").is_none());
        hints.insert_value("image-data", &"invalid".to_variant());
        assert!(hint_image(&hints, "image-data").is_none());
    }

    #[test]
    fn open_application_is_distinct_from_content_and_message_actions() {
        for (id, label, expected) in [
            ("mail-unread-symbolic", "Open Application", true),
            ("open_app", "Open", true),
            ("action1", "Open", false),
            ("folder", "Open Folder", false),
            ("mail-mark-read", "Mark as Read", false),
            ("reply", "Reply", false),
            ("dismiss", "Dismiss", false),
        ] {
            let action = NotificationAction {
                id: id.into(),
                label: label.into(),
            };
            assert_eq!(action.opens_application(), expected, "{id}");
        }
    }

    #[test]
    fn native_notification_config_preserves_module_settings() {
        let cfg =
            NotifyConfig::from_json(include_str!("../../.config/arch/notifications/config.json"))
                .unwrap();
        assert_eq!(cfg.control_center_width, 380);
        assert_eq!(cfg.notification_window_width, 340);
        assert_eq!(cfg.mic_label, crate::icons::glyph("mic"));
        assert_eq!(cfg.timeout_low, 3);
        let css = include_str!("../../.config/arch/notifications/style.css");
        assert!(css.contains("../../waybar/popup.css"));
    }

    fn sample(summary: &str) -> NotificationParam {
        NotificationParam {
            id: 0,
            app_name: "test".into(),
            app_icon: String::new(),
            summary: summary.into(),
            body: String::new(),
            inline_image: None,
            has_default_action: false,
            resident: false,
            actions: Vec::new(),
            urgency: Urgency::Normal,
            category: String::new(),
            desktop_entry: String::new(),
            sender: String::new(),
            app_id: String::new(),
            activation_token: None,
            screenshot_path: None,
            sound: None,
            reminder_id: None,
            sound_file: None,
            suppress_sound: false,
            sync_tag: None,
            bypass_dnd: false,
            transient: false,
            progress: None,
            muted: false,
            image_path: None,
            image_data: None,
            action_icons: false,
            expire_timeout: -1,
        }
    }

    #[test]
    fn synchronous_tag_replaces_existing_card_without_duplicates() {
        let mut store = NotificationStore::new(NotifyConfig::default());
        let mut p1 = sample("Volume");
        p1.sync_tag = Some("download_progress".into());
        p1.progress = Some(40);
        let r1 = store.upsert(p1);
        assert_eq!(store.count(), 1);

        let mut p2 = sample("Volume");
        p2.sync_tag = Some("download_progress".into());
        p2.progress = Some(65);
        let r2 = store.upsert(p2);
        assert_eq!(r1.id, r2.id);
        assert_eq!(store.count(), 1);
        assert_eq!(store.find(r1.id).unwrap().progress, Some(65));
    }

    #[test]
    fn hardware_osd_is_transient_even_without_sender_hint() {
        let mut store = NotificationStore::new(NotifyConfig::default());
        for tag in [
            "volume_notif",
            "microphone_notif",
            "brightness_notif",
            "keyboard_brightness_notif",
            "screen_brightness",
            "keyboard_brightness",
        ] {
            let mut item = sample("Hardware");
            item.sync_tag = Some(tag.into());
            let first = store.upsert(item.clone());
            assert_eq!(first.timeout_secs, Some(1));
            assert!(store.find(first.id).is_none());
            assert_eq!(store.upsert(item.clone()).id, first.id);
            assert_eq!(store.count(), 0);
            store.panel_open = true;
            assert!(!store.upsert(item).show_popup);
            store.panel_open = false;
        }
    }

    #[test]
    fn cleanup_removes_history_and_preserves_live_osds_and_dnd() {
        let mut store = NotificationStore::new(NotifyConfig::default());
        let notification = store.upsert(sample("History")).id;
        let mut osd = sample("Volume");
        osd.sync_tag = Some("volume_notif".into());
        let transient = store.upsert(osd.clone()).id;
        store.dnd = true;
        assert_eq!(store.clear_history(), vec![notification]);
        assert!(store.dnd);
        assert_eq!(store.count(), 0);
        assert!(store.get(transient).is_some());
        store.dnd = false;
        assert_eq!(store.upsert(osd).id, transient);
        assert!(store.clear_history().is_empty());
    }

    #[test]
    fn transient_replacements_have_independent_popup_lifetimes() {
        let mut store = NotificationStore::new(NotifyConfig::default());
        let mut volume = sample("Feedback");
        volume.transient = true;
        volume.sync_tag = Some("volume_notif".into());
        let id = store.upsert(volume.clone()).id;
        assert_eq!(store.upsert(volume.clone()).id, id);
        let mut microphone = volume.clone();
        microphone.sync_tag = Some("microphone_notif".into());
        let mic_id = store.upsert(microphone).id;
        assert_ne!(id, mic_id);
        assert_eq!(store.count(), 0);
        assert!(store.close(mic_id));
        assert_eq!(store.expire_popup(id), Some(REASON_EXPIRED));
        assert_ne!(store.upsert(volume.clone()).id, id);
        store.panel_open = true;
        store.dismiss_transient_popups();
        assert!(!store.upsert(volume).show_popup);
        assert!(store.close_all().is_empty());
    }

    #[test]
    fn explicit_replacement_can_change_retention() {
        let mut store = NotificationStore::new(NotifyConfig::default());
        let mut item = sample("Volume");
        item.progress = Some(30);
        item.id = store.upsert(item.clone()).id;
        let id = item.id;
        item.transient = true;
        assert_eq!(store.upsert(item.clone()).id, id);
        assert_eq!(store.count(), 0);
        item.transient = false;
        assert_eq!(store.upsert(item).id, id);
        assert_eq!(store.expire_popup(id), None);
        assert_eq!(store.count(), 1);
    }

    #[test]
    fn popup_timeout_policy() {
        let mut store = NotificationStore::new(NotifyConfig::default());
        for (category, secs) in [
            ("", 3),
            ("im.received", 3),
            ("screenshot.saved", 2),
            ("success", 2),
            ("transfer.complete", 2),
            ("power.connected", 2),
            ("battery.charging", 2),
            ("alarm.calendar", 4),
            ("calendar.reminder", 4),
            ("battery.low", 5),
            ("warning", 5),
            ("transfer.error", 5),
            ("error", 5),
        ] {
            let mut p = sample("Timing");
            p.category = category.into();
            p.expire_timeout = 9000;
            assert_eq!(
                store.upsert(p.clone()).timeout_secs,
                Some(secs),
                "{category}"
            );
            p.expire_timeout = 0;
            assert_eq!(store.upsert(p).timeout_secs, None);
        }
    }

    #[test]
    fn dnd_silences_critical_browser_alerts_and_hides_existing_popups() {
        for (name, entry, app_id) in [
            ("Google Chrome", "", ""),
            ("YouTube", "google-chrome.desktop", ""),
            ("Website", "", "org.mozilla.firefox"),
        ] {
            let mut store = NotificationStore::new(NotifyConfig::default());
            let mut alert = sample("Web notification");
            alert.app_name = name.into();
            alert.desktop_entry = entry.into();
            alert.app_id = app_id.into();
            alert.urgency = Urgency::Critical;
            alert.bypass_dnd = true;
            let first = store.upsert(alert.clone());
            assert!(first.show_popup);
            store.dnd = true;
            assert_eq!(store.dnd_suppressed_ids(), vec![first.id]);
            alert.id = first.id;
            assert!(!store.upsert(alert).show_popup);
            assert_eq!(store.count(), 1);
        }
    }

    #[test]
    fn dnd_allows_critical_alerts_and_hardware_osds() {
        let mut store = NotificationStore::new(NotifyConfig::default());
        store.dnd = true;

        let normal = store.upsert(sample("Normal"));
        assert!(!normal.show_popup);
        assert_eq!(normal.timeout_secs, Some(3));

        let mut crit = sample("Critical");
        crit.urgency = Urgency::Critical;
        crit.bypass_dnd = true;
        let res = store.upsert(crit.clone());
        assert!(res.show_popup);
        assert_eq!(res.timeout_secs, None);
        assert!(store.get(res.id).is_some());

        for tag in [
            "volume_notif",
            "brightness_notif",
            "microphone_notif",
            "keyboard_brightness_notif",
        ] {
            let mut level = sample("Level");
            level.sync_tag = Some(tag.into());
            level.bypass_dnd = true;
            let osd = store.upsert(level);
            assert!(osd.show_popup);
            assert!(store.get(osd.id).is_some());
        }
        assert_eq!(store.dnd_suppressed_ids(), vec![normal.id]);
        assert_eq!(store.count(), 2);

        store.dnd = false;
        let res = store.upsert(crit);
        assert!(res.show_popup);
        assert_eq!(res.timeout_secs, None);
    }

    #[test]
    fn duplicate_percentage_body_is_suppressed_and_img_extracted() {
        let mut p = sample("Volume");
        p.progress = Some(42);
        p.body = "42%".into();
        assert_eq!(p.visible_body(), None);

        let (text, src) = extract_inline_image(r#"Hello <img src="/tmp/a.png"/> world"#);
        assert_eq!(text, "Hello  world");
        assert_eq!(src.as_deref(), Some("/tmp/a.png"));
    }

    #[test]
    fn status_json_matches_waybar_classes() {
        let mut store = NotificationStore::new(NotifyConfig::default());
        assert!(store.status_json().contains(r#""alt":"none""#));
        store.upsert(sample("Ping"));
        assert!(store.status_json().contains(r#""alt":"notification""#));
        store.dnd = true;
        assert!(store.status_json().contains(r#""alt":"dnd-notification""#));
        store.close_all();
        assert!(store.status_json().contains(r#""alt":"dnd-none""#));
    }
}
