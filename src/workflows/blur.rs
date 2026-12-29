//! Hyprland owns live blur. Only explicit edits update the session defaults.
use super::runtime::{self, eval, hypr, lock, save, state};
use crate::common::{Result, fail};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct Blur {
    pub enabled: bool,
    pub size: u8,
    pub passes: u8,
}

impl Blur {
    pub fn current() -> Result<Self> {
        let number = |key| -> Result<u8> {
            Ok(hypr(&["getoption", key])?["int"]
                .as_u64()
                .ok_or("Missing Hyprland blur parameter")?
                .try_into()?)
        };
        Ok(Self {
            enabled: hypr(&["getoption", "decoration:blur:enabled"])?["bool"]
                .as_bool()
                .ok_or("Missing Hyprland blur switch")?,
            size: number("decoration:blur:size")?,
            passes: number("decoration:blur:passes")?,
        })
    }

    pub fn change(edit: impl FnOnce(&mut Self)) -> Result<Self> {
        let _lock = lock("blur")?;
        let before = Self::current()?;
        let mut next = before;
        edit(&mut next);
        if next.enabled && next.passes == 0 {
            next.passes = 2;
        }
        next.apply()?;
        if let Err(error) = save(
            state()?.join("system-blur.json"),
            serde_json::to_vec(&next)?,
        ) {
            let _ = before.apply();
            return Err(error);
        }
        Ok(next)
    }

    fn apply(self) -> Result<()> {
        eval(&format!(
            "hl.config({{ decoration = {{ blur = {{ enabled = {}, size = {}, passes = {} }} }} }})",
            self.enabled, self.size, self.passes
        ))
    }
}

pub(crate) fn opacity() -> u8 {
    state()
        .ok()
        .and_then(|dir| {
            runtime::text(dir.join("window-opacity"))
                .trim()
                .parse()
                .ok()
        })
        .filter(|v| (20..=100).contains(v))
        .unwrap_or(75)
}

pub(crate) fn set_opacity(percent: u8) -> Result<()> {
    if !(20..=100).contains(&percent) {
        return fail("Window opacity must be 20–100%");
    }
    let _lock = lock("appearance")?;
    let path = state()?.join("window-opacity");
    let old = opacity();
    eval(&format!("archSetWindowOpacity({percent})"))?;
    if let Err(error) = save(&path, percent.to_string())
        .and_then(|_| crate::desktop::sync_glass(&runtime::config()?))
    {
        let _ = save(&path, old.to_string());
        let _ = eval(&format!("archSetWindowOpacity({old})"));
        let _ = crate::desktop::sync_glass(&runtime::config()?);
        return Err(error);
    }
    super::appearance::reload_css();
    Ok(())
}
