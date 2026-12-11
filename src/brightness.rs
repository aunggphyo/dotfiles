//! Display backlight control through the Linux sysfs ABI.
use crate::common::{Result, fail};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

pub mod keyboard;

const ROOT: &str = "/sys/class/backlight";
const HELP: &str =
    "Usage: arch brightness [--get | --set PERCENT | --inc [STEP] | --dec [STEP] | --list | --json]
Default action: --get. Default step: 5 percentage points.
Percentages are integers from 0 to 100; steps are 1 to 100.
Writes are clamped to 5–100% (at least one hardware unit).
The first device in name order is selected. Writes use sysfs with a logind session fallback.";

#[derive(Debug, PartialEq)]
enum Action {
    Get,
    Set(u32),
    Inc(u32),
    Dec(u32),
    List,
    Json,
    Help,
}

fn percent(text: &str, minimum: u32) -> Result<u32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return fail("Invalid percentage: use an integer from 0 to 100 (steps: 1 to 100)");
    }
    match text.parse::<u32>() {
        Ok(value) if (minimum..=100).contains(&value) => Ok(value),
        _ => fail("Percentage out of range: use 0 to 100 (steps: 1 to 100)"),
    }
}

fn parse(args: &[String]) -> Result<Action> {
    let Some(flag) = args.first() else {
        return Ok(Action::Get);
    };
    let flag = flag.strip_prefix("--").unwrap_or(flag);
    match (flag, &args[1..]) {
        ("get", []) => Ok(Action::Get),
        ("list", []) => Ok(Action::List),
        ("json", []) => Ok(Action::Json),
        ("help" | "-h", []) => Ok(Action::Help),
        ("set", [value]) => Ok(Action::Set(percent(value, 0)?)),
        ("inc", []) => Ok(Action::Inc(5)),
        ("dec", []) => Ok(Action::Dec(5)),
        ("inc", [value]) => Ok(Action::Inc(percent(value, 1)?)),
        ("dec", [value]) => Ok(Action::Dec(percent(value, 1)?)),
        _ => fail(HELP),
    }
}

fn io_error(path: &Path, error: io::Error) -> String {
    if error.kind() == io::ErrorKind::PermissionDenied {
        format!(
            "Permission denied: {}. Ask your administrator to grant your user access to this attribute (write access for brightness changes) through a narrowly scoped udev/logind policy. Arch does not elevate privileges or change permissions.",
            path.display()
        )
    } else {
        format!("Cannot access {}: {error}", path.display())
    }
}

fn read_value(path: &Path) -> Result<u32> {
    let text = fs::read_to_string(path).map_err(|e| io_error(path, e))?;
    text.trim()
        .parse()
        .map_err(|_| format!("Invalid backlight value in {}", path.display()).into())
}

fn devices(root: &Path) -> Result<Vec<PathBuf>> {
    let entries = fs::read_dir(root).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            format!("No backlight devices: {} is unavailable. This hardware or driver does not expose a Linux backlight interface.", root.display())
        } else {
            io_error(root, e)
        }
    })?;
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| io_error(root, e))?;
        let kind = entry.file_type().map_err(|e| io_error(&entry.path(), e))?;
        if kind.is_dir() || kind.is_symlink() {
            paths.push(entry.path());
        }
    }
    paths.sort_unstable();
    if paths.is_empty() {
        return fail(
            "No backlight devices found. This hardware or driver does not expose a Linux backlight interface.",
        );
    }
    Ok(paths)
}

struct Backlight {
    path: PathBuf,
    brightness: u32,
    actual: u32,
    max: u32,
}

// u64 intermediates prevent overflow even at the largest u32 hardware limit.
fn percentage(raw: u32, max: u32) -> u32 {
    ((u64::from(raw) * 100 + u64::from(max) / 2) / u64::from(max)) as u32
}

fn raw_value(percent: u32, max: u32) -> u32 {
    let minimum = (u64::from(max) * 5).div_ceil(100);
    ((u64::from(percent) * u64::from(max) + 50) / 100).clamp(minimum, u64::from(max)) as u32
}

impl Backlight {
    fn read(path: PathBuf) -> Result<Self> {
        let max = read_value(&path.join("max_brightness"))?;
        let brightness = read_value(&path.join("brightness"))?;
        let actual = read_value(&path.join("actual_brightness"))?;
        if max == 0 || brightness > max || actual > max {
            return fail(format!(
                "Invalid backlight limits in {}: brightness={brightness}, actual_brightness={actual}, max_brightness={max}",
                path.display()
            ));
        }
        Ok(Self {
            path,
            brightness,
            actual,
            max,
        })
    }

    fn set(&self, percent: u32) -> Result<String> {
        let raw = raw_value(percent, self.max);
        if let Err(write_error) = write_value(&self.path.join("brightness"), raw) {
            // Use the same session-authorized fallback for keyboard shortcuts
            // and the notification center, without changing sysfs permissions.
            if self.path.parent() != Some(Path::new(ROOT)) {
                return Err(write_error);
            }
            use gio::glib::variant::ToVariant;
            let device_name = self
                .path
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or("Invalid backlight device name")?;
            let bus = crate::bus::connect(gio::BusType::System)?;
            crate::bus::call(
                &bus,
                "org.freedesktop.login1",
                "/org/freedesktop/login1/session/auto",
                "org.freedesktop.login1.Session",
                "SetBrightness",
                Some(&("backlight", device_name, raw).to_variant()),
            )
            .map_err(|err| format!("{write_error}. logind: {err}"))?;
        }
        Ok(percentage(raw, self.max).to_string())
    }
}

fn write_value(path: &Path, value: u32) -> Result<()> {
    // Open an existing attribute only; never create a missing sysfs file.
    let mut file = fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(path)
        .map_err(|e| io_error(path, e))?;
    // sysfs store callbacks must receive the whole number in one write.
    // Ten decimal digits (u32::MAX) plus a newline fit on the stack.
    let mut buffer = [0; 11];
    let mut cursor = io::Cursor::new(buffer.as_mut_slice());
    writeln!(cursor, "{value}")?;
    let length = cursor.position() as usize;
    file.write_all(&buffer[..length])
        .map_err(|e| io_error(path, e))?;
    Ok(())
}

fn execute(root: &Path, action: Action) -> Result<String> {
    if action == Action::Help {
        return Ok(HELP.into());
    }
    let paths = devices(root)?;
    if action == Action::List {
        let mut output = String::new();
        for (index, path) in paths.into_iter().enumerate() {
            let device = Backlight::read(path)?;
            use std::fmt::Write;
            writeln!(
                output,
                "{}{}\t{}%",
                if index == 0 { "* " } else { "  " },
                device
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy(),
                percentage(device.actual, device.max)
            )?;
        }
        return Ok(output);
    }
    let device = Backlight::read(
        paths
            .into_iter()
            .next()
            .ok_or("No backlight devices found")?,
    )?;
    let current = percentage(device.actual, device.max);
    match action {
        Action::Get => Ok(current.to_string()),
        Action::Json => Ok(serde_json::json!({
            "text": format!("{current}%"),
            "tooltip": format!("{}: {current}%", device.path.file_name().unwrap_or_default().to_string_lossy()),
            "percentage": current,
            "class": "backlight"
        }).to_string()),
        // Use the requested level for adjustments: actual_brightness can lag writes.
        Action::Set(value) => device.set(value),
        Action::Inc(step) => device.set(percentage(device.brightness, device.max).saturating_add(step).min(100)),
        Action::Dec(step) => device.set(percentage(device.brightness, device.max).saturating_sub(step)),
        Action::Help | Action::List => Ok(String::new()),
    }
}

pub(crate) fn read_percent() -> Result<u32> {
    let paths = devices(Path::new(ROOT))?;
    let device = Backlight::read(
        paths
            .into_iter()
            .next()
            .ok_or("No backlight devices found")?,
    )?;
    Ok(percentage(device.actual, device.max))
}

pub(crate) fn set_percent(percent: u32) -> Result<()> {
    let paths = devices(Path::new(ROOT))?;
    let device = Backlight::read(
        paths
            .into_iter()
            .next()
            .ok_or("No backlight devices found")?,
    )?;
    device.set(percent)?;
    Ok(())
}

pub fn main(args: &[String]) -> Result<()> {
    let action = parse(args)?;
    let changed = matches!(action, Action::Set(_) | Action::Inc(_) | Action::Dec(_));
    let output = execute(Path::new(ROOT), action)?;
    if changed {
        crate::controls::notify_level(
            "Brightness",
            "",
            Path::new("display-brightness-symbolic"),
            output.parse()?,
            "screen_brightness",
        );
    } else if !output.is_empty() {
        println!("{}", output.trim_end());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(root: &Path, name: &str, brightness: u32, actual: u32, max: u32) -> PathBuf {
        let path = root.join(name);
        fs::create_dir(&path).unwrap();
        for (file, value) in [
            ("brightness", brightness),
            ("actual_brightness", actual),
            ("max_brightness", max),
        ] {
            fs::write(path.join(file), value.to_string()).unwrap();
        }
        path
    }

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|s| (*s).into()).collect()
    }

    #[test]
    fn conversions_round_without_overflow() {
        for (raw, max, expected) in [
            (0, 937, 0),
            (468, 937, 50),
            (937, 937, 100),
            (1, 3, 33),
            (2, 3, 67),
            (u32::MAX, u32::MAX, 100),
        ] {
            assert_eq!(percentage(raw, max), expected);
        }
        assert_eq!(raw_value(50, 937), 469);
        assert_eq!(raw_value(100, u32::MAX), u32::MAX);
        assert_eq!(raw_value(50, u32::MAX), 2_147_483_648);
    }

    #[test]
    fn limits_preserve_nonzero_safe_minimum() {
        for max in [1, 3, 19, 100, 937, u32::MAX] {
            for percent in 0..=100 {
                let raw = raw_value(percent, max);
                assert!(raw > 0 && raw <= max);
                assert!(u64::from(raw) * 100 >= u64::from(max) * 5);
            }
        }
        assert_eq!(raw_value(0, 937), 47);
        assert_eq!(raw_value(100, 937), 937);
    }

    #[test]
    fn parser_preserves_aliases_and_validates_percentages() {
        assert_eq!(parse(&[]).unwrap(), Action::Get);
        for flag in ["get", "--get"] {
            assert_eq!(parse(&args(&[flag])).unwrap(), Action::Get);
        }
        assert_eq!(parse(&args(&["--inc"])).unwrap(), Action::Inc(5));
        assert_eq!(parse(&args(&["dec"])).unwrap(), Action::Dec(5));
        assert_eq!(parse(&args(&["--set", "0"])).unwrap(), Action::Set(0));
        assert_eq!(parse(&args(&["--set", "100"])).unwrap(), Action::Set(100));
        assert_eq!(parse(&args(&["--inc", "7"])).unwrap(), Action::Inc(7));
        assert_eq!(parse(&args(&["--dec", "7"])).unwrap(), Action::Dec(7));
        for value in [
            "",
            "-1",
            "101",
            "5.5",
            "NaN",
            "+5",
            " 5",
            "50%",
            "999999999999",
        ] {
            assert!(parse(&args(&["--set", value])).is_err(), "{value}");
        }
        for values in [
            &["--inc", "0"][..],
            &["--dec", "101"],
            &["--set"],
            &["--get", "5"],
            &["--json", "--inc"],
            &["invalid"],
        ] {
            assert!(parse(&args(values)).is_err());
        }
    }

    #[test]
    fn selection_is_sorted_and_follows_sysfs_symlinks() {
        let root = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        device(root.path(), "z-panel", 80, 80, 100);
        let first = device(target.path(), "panel", 40, 30, 100);
        std::os::unix::fs::symlink(first, root.path().join("a-panel")).unwrap();
        fs::write(root.path().join("ignored-file"), "").unwrap();
        assert_eq!(execute(root.path(), Action::Get).unwrap(), "30");
        assert_eq!(
            execute(root.path(), Action::List).unwrap(),
            "* a-panel\t30%\n  z-panel\t80%\n"
        );
        execute(root.path(), Action::Inc(5)).unwrap();
        assert_eq!(
            read_value(&root.path().join("a-panel/brightness")).unwrap(),
            45
        );
        assert_eq!(
            read_value(&root.path().join("z-panel/brightness")).unwrap(),
            80
        );
    }

    #[test]
    fn writes_clamp_and_json_uses_actual_brightness() {
        let root = tempfile::tempdir().unwrap();
        let path = device(root.path(), "panel", 98, 42, 100);
        for (action, expected) in [
            (Action::Inc(5), 100),
            (Action::Dec(100), 5),
            (Action::Set(0), 5),
            (Action::Set(50), 50),
        ] {
            execute(root.path(), action).unwrap();
            assert_eq!(read_value(&path.join("brightness")).unwrap(), expected);
        }
        let json: serde_json::Value =
            serde_json::from_str(&execute(root.path(), Action::Json).unwrap()).unwrap();
        assert_eq!(json["percentage"], 42);
        assert_eq!(json["text"], "42%");
        assert_eq!(json["class"], "backlight");
        assert!(json["tooltip"].as_str().unwrap().contains("panel"));
    }

    #[test]
    fn missing_and_invalid_devices_fail_without_writing() {
        let root = tempfile::tempdir().unwrap();
        assert!(
            execute(root.path(), Action::Get)
                .unwrap_err()
                .to_string()
                .contains("No backlight devices")
        );
        assert!(execute(&root.path().join("missing"), Action::Get).is_err());
        let path = device(root.path(), "panel", 10, 10, 0);
        assert!(execute(root.path(), Action::Set(50)).is_err());
        assert_eq!(read_value(&path.join("brightness")).unwrap(), 10);
        fs::write(path.join("max_brightness"), "100").unwrap();
        fs::write(path.join("actual_brightness"), "101").unwrap();
        assert!(execute(root.path(), Action::Get).is_err());
        fs::write(path.join("actual_brightness"), "invalid").unwrap();
        assert!(execute(root.path(), Action::Get).is_err());
        fs::remove_file(path.join("actual_brightness")).unwrap();
        assert!(execute(root.path(), Action::Get).is_err());
        let backlight = Backlight {
            path: path.clone(),
            brightness: 10,
            actual: 10,
            max: 100,
        };
        fs::remove_file(path.join("brightness")).unwrap();
        assert!(backlight.set(50).is_err());
        assert!(!path.join("brightness").exists());
    }

    #[test]
    fn permission_error_explains_manual_device_access() {
        let message = io_error(
            Path::new("/sys/class/backlight/panel/brightness"),
            io::Error::from(io::ErrorKind::PermissionDenied),
        );
        assert!(message.contains("Permission denied"));
        assert!(message.contains("udev/logind"));
        assert!(message.contains("does not elevate privileges"));
    }
}
