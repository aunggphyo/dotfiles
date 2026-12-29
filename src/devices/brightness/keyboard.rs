//! Keyboard LEDs use a separate sysfs class and may safely be switched off.
use super::{io_error, percentage, read_value, write_value};
use crate::common::{Result, fail};
use std::{
    env, fs,
    path::{Component, Path, PathBuf},
};

fn select(root: &Path, requested: Option<&str>) -> Result<PathBuf> {
    if let Some(name) = requested.filter(|s| !s.is_empty()) {
        let mut components = Path::new(name).components();
        if !matches!(components.next(), Some(Component::Normal(_)))
            || components.next().is_some()
            || name.contains('/')
        {
            return fail("KBD_BACKLIGHT_DEVICE must be a device name, not a path");
        }
        return Ok(root.join(name));
    }
    let entries = fs::read_dir(root).map_err(|e| io_error(root, e))?;
    let mut selected: Option<PathBuf> = None;
    for entry in entries {
        let entry = entry.map_err(|e| io_error(root, e))?;
        if !entry
            .file_name()
            .as_encoded_bytes()
            .windows(13)
            .any(|s| s == b"kbd_backlight")
        {
            continue;
        }
        let kind = entry.file_type().map_err(|e| io_error(&entry.path(), e))?;
        if kind.is_dir() || kind.is_symlink() {
            let path = entry.path();
            if selected.as_ref().is_none_or(|first| path < *first) {
                selected = Some(path);
            }
        }
    }
    selected.ok_or_else(|| "No keyboard backlight device found in /sys/class/leds; the kernel driver must expose a kbd_backlight LED device".into())
}

const ROOT: &str = "/sys/class/leds";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Keyboard {
    pub path: PathBuf,
    pub current: u32,
    pub max: u32,
}

impl Keyboard {
    pub fn discover() -> Result<Self> {
        let requested = env::var("KBD_BACKLIGHT_DEVICE").ok();
        let path = select(Path::new(ROOT), requested.as_deref())?;
        let keyboard = Self::read(path)?;
        // A read-only LED needs a session authorized to use logind's LED API.
        if rustix::fs::access(
            keyboard.path.join("brightness"),
            rustix::fs::Access::WRITE_OK,
        )
        .is_err()
        {
            let bus = crate::bus::connect(gio::BusType::System)?;
            let session = crate::bus::properties(
                &bus,
                "org.freedesktop.login1",
                "/org/freedesktop/login1/session/auto",
                "org.freedesktop.login1.Session",
            )?;
            if session.lookup::<bool>("Active").ok().flatten() != Some(true) {
                return fail("No active session for keyboard brightness control");
            }
        }
        Ok(keyboard)
    }

    pub fn read(path: PathBuf) -> Result<Self> {
        let current = read_value(&path.join("brightness"))?;
        let max = read_value(&path.join("max_brightness"))?;
        if max == 0 || current > max {
            return fail(format!(
                "Invalid keyboard backlight levels in {}",
                path.display()
            ));
        }
        Ok(Self { path, current, max })
    }

    pub fn percent(&self, level: u32) -> u32 {
        percentage(level, self.max)
    }

    pub fn set(&self, raw: u32) -> Result<Self> {
        if raw > self.max {
            return fail("Keyboard brightness is out of range");
        }
        write(&self.path, raw)?;
        Self::read(self.path.clone())
    }
}

fn write(path: &Path, raw: u32) -> Result<()> {
    match write_value(&path.join("brightness"), raw) {
        Err(error) if path.parent() == Some(Path::new(ROOT)) => {
            super::set_via_logind(path, "leds", raw)
                .map_err(|err| format!("{error}. logind: {err}").into())
        }
        result => result,
    }
}

fn execute(root: &Path, requested: Option<&str>, action: &str) -> Result<u32> {
    let path = select(root, requested)?;
    let Keyboard { path, current, max } = Keyboard::read(path)?;
    if action == "get" {
        return Ok(percentage(current, max));
    }
    let step = if max <= 10 { 1 } else { max.div_ceil(10) };
    let next = match action {
        "inc" => current.saturating_add(step).min(max),
        "dec" => current.saturating_sub(step),
        "cycle" | "toggle" => {
            if current == max {
                0
            } else {
                current.saturating_add(step).min(max)
            }
        }
        _ => return fail("Invalid keyboard backlight action"),
    };
    write(&path, next)?;
    Ok(percentage(next, max))
}

pub fn control(action: &str) -> Result<()> {
    let requested = match env::var("KBD_BACKLIGHT_DEVICE") {
        Ok(value) => Some(value),
        Err(env::VarError::NotPresent) => None,
        Err(error) => return Err(error.into()),
    };
    let value = execute(Path::new(ROOT), requested.as_deref(), action)?;
    if action == "get" {
        println!("{value}%");
    } else {
        crate::devices::controls::notify_level(
            "Keyboard brightness",
            "",
            &crate::icons::path("sun-dim"),
            value,
            "keyboard_brightness_notif",
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(root: &Path, name: &str, current: u32, max: u32) -> PathBuf {
        let path = root.join(name);
        fs::create_dir(&path).unwrap();
        fs::write(path.join("brightness"), current.to_string()).unwrap();
        fs::write(path.join("max_brightness"), max.to_string()).unwrap();
        path
    }

    #[test]
    fn discovers_sorted_keyboard_leds_and_respects_override() {
        let root = tempfile::tempdir().unwrap();
        let other = device(root.path(), "z::kbd_backlight", 2, 3);
        let first = device(root.path(), "a::kbd_backlight", 1, 3);
        device(root.path(), "0::capslock", 0, 1);
        assert_eq!(select(root.path(), None).unwrap(), first);
        assert_eq!(select(root.path(), Some("")).unwrap(), first);
        assert_eq!(
            select(root.path(), Some("z::kbd_backlight")).unwrap(),
            other
        );
        assert_eq!(execute(root.path(), None, "get").unwrap(), 33);
        for name in ["../escape", "/absolute", "a/b", ".", "..", "a/"] {
            assert!(select(root.path(), Some(name)).is_err());
        }
    }

    #[test]
    fn preserves_steps_limits_cycle_and_toggle() {
        let root = tempfile::tempdir().unwrap();
        let path = device(root.path(), "test::kbd_backlight", 0, 3);
        for (action, expected) in [
            ("dec", 0),
            ("inc", 1),
            ("cycle", 2),
            ("toggle", 3),
            ("inc", 3),
            ("cycle", 0),
        ] {
            assert_eq!(
                execute(root.path(), None, action).unwrap(),
                percentage(expected, 3)
            );
            assert_eq!(read_value(&path.join("brightness")).unwrap(), expected);
        }
        fs::write(path.join("max_brightness"), u32::MAX.to_string()).unwrap();
        execute(root.path(), None, "inc").unwrap();
        assert_eq!(
            read_value(&path.join("brightness")).unwrap(),
            u32::MAX.div_ceil(10)
        );
    }

    #[test]
    fn unsupported_and_invalid_devices_return_errors() {
        let root = tempfile::tempdir().unwrap();
        assert!(execute(root.path(), None, "get").is_err());
        assert!(execute(root.path(), Some("missing"), "inc").is_err());
        let path = device(root.path(), "test::kbd_backlight", 1, 0);
        assert!(execute(root.path(), None, "inc").is_err());
        fs::write(path.join("max_brightness"), "1").unwrap();
        fs::write(path.join("brightness"), "2").unwrap();
        assert!(execute(root.path(), None, "dec").is_err());
        fs::write(path.join("brightness"), "bad").unwrap();
        assert!(execute(root.path(), None, "get").is_err());
        fs::remove_file(path.join("brightness")).unwrap();
        assert!(execute(root.path(), None, "inc").is_err());
        assert!(!path.join("brightness").exists());
    }
}
