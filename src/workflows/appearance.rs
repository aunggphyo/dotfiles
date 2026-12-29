//! Desktop color preference and the existing wallpaper palette workflow.
use super::runtime::{config, exists, lock, save, state};
use crate::common::{Result, fail};
use gio::prelude::*;
use serde::{Deserialize, Serialize};

const SCHEMA: &str = "org.gnome.desktop.interface";
pub(crate) const KEY: &str = "color-scheme";

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Appearance {
    Light,
    Dark,
    #[default]
    Auto,
}

impl Appearance {
    fn preference(self) -> Option<&'static str> {
        match self {
            Self::Light => Some("prefer-light"),
            Self::Dark => Some("prefer-dark"),
            Self::Auto => None,
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Override {
    mode: Appearance,
    previous: Option<String>,
    #[serde(default)]
    applied: Option<String>,
}

fn path() -> Result<std::path::PathBuf> {
    Ok(state()?.join("appearance.json"))
}

fn saved() -> Override {
    path()
        .ok()
        .and_then(|path| crate::common::read_json(&path).ok())
        .unwrap_or_default()
}

pub(crate) fn settings() -> Option<gio::Settings> {
    let schema = gio::SettingsSchemaSource::default()?.lookup(SCHEMA, true)?;
    schema
        .has_key(KEY)
        .then(|| gio::Settings::new_full(&schema, gio::SettingsBackend::NONE, None))
}

pub(crate) fn available() -> bool {
    settings().is_some_and(|settings| settings.is_writable(KEY))
        && exists("wallust")
        && config().is_ok_and(|path| path.join("hypr/rofi/.current_wallpaper").is_file())
}

pub(crate) fn current() -> Option<(Appearance, String)> {
    let scheme = settings()?.string(KEY);
    let mode = saved().mode;
    let mode = if mode.preference() == Some(scheme.as_str()) {
        mode
    } else {
        Appearance::Auto
    };
    Some((mode, scheme.into()))
}

fn write_preference(settings: &gio::Settings, value: Option<&str>) -> Result<()> {
    if let Some(value) = value {
        settings.set_string(KEY, value)?;
    } else {
        settings.reset(KEY);
    }
    gio::Settings::sync();
    Ok(())
}

pub(crate) fn set(mode: Appearance) -> Result<()> {
    let _lock = lock("appearance")?;
    let settings = settings().ok_or("System appearance settings are unavailable")?;
    if !settings.is_writable(KEY) {
        return fail("System appearance settings are read-only");
    }
    let old = saved();
    let current_value = settings
        .user_value(KEY)
        .and_then(|value| value.get::<String>());
    let previous = if current().is_some_and(|(mode, _)| mode != Appearance::Auto) {
        old.previous.clone()
    } else {
        current_value.clone()
    };
    let next = Override {
        mode,
        previous,
        applied: old.applied.clone(),
    };
    let value = mode.preference().or(next.previous.as_deref());
    let path = path()?;
    save(&path, serde_json::to_vec(&next)?)?;
    if let Err(error) = write_preference(&settings, value).and_then(|()| apply_if_changed(next)) {
        let _ = save(&path, serde_json::to_vec(&old)?);
        let _ = write_preference(&settings, current_value.as_deref());
        let _ = refresh();
        return Err(error);
    }
    Ok(())
}

pub(crate) fn follow_system() -> Result<()> {
    let _lock = lock("appearance")?;
    let mut appearance = saved();
    appearance.mode = Appearance::Auto;
    appearance.previous = None;
    save(path()?, serde_json::to_vec(&appearance)?)?;
    apply_if_changed(appearance)
}

pub(crate) fn restore() -> Result<()> {
    if !path()?.is_file() {
        return Ok(());
    }
    let _lock = lock("appearance")?;
    apply_if_changed(saved())
}

fn apply_if_changed(mut appearance: Override) -> Result<()> {
    let (_, scheme) = current().ok_or("System appearance settings are unavailable")?;
    let override_css = config()?.join("waybar/appearance.css");
    let css = super::runtime::text(&override_css);
    let light = scheme == "prefer-light";
    if appearance.applied.as_deref() != Some(&scheme)
        || css.contains("@define-color") != light
        || !override_css.is_file()
    {
        refresh()?;
        appearance.applied = Some(scheme);
        save(path()?, serde_json::to_vec(&appearance)?)?;
    }
    Ok(())
}

fn refresh() -> Result<()> {
    let light = settings().is_some_and(|settings| settings.string(KEY) == "prefer-light");
    let config = config()?;
    crate::desktop::sync_appearance(&config, light)?;
    let terminal = config.join("ghostty/appearance.conf");
    if config.join("ghostty/config").is_file() {
        save(
            &terminal,
            if light {
                "config-file = ?wallust.conf\n"
            } else {
                ""
            },
        )?;
    }
    super::wallpaper::colors(None)?;
    reload_css();
    Ok(())
}

pub(super) fn reload_css() {
    if let Ok(bus) = crate::bus::connect(gio::BusType::Session) {
        let _ = bus.call_sync(
            Some("org.arch.Notify"),
            "/org/arch/Notify",
            "org.arch.Notify",
            "ReloadCss",
            None,
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            2000,
            gio::Cancellable::NONE,
        );
    }
}

pub(super) fn palette() -> Option<&'static str> {
    // Honor the desktop preference after appearance has been enabled in Arch.
    if !path().ok()?.is_file() {
        return None;
    }
    match settings()?.string(KEY).as_str() {
        "prefer-light" => Some("light16"),
        "prefer-dark" => Some("dark16"),
        _ => None,
    }
}
