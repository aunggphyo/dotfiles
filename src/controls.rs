//! Small native controls using the desktop's existing system utilities.
//! Derived from KoolDots / LinuxBeginnings controls; GPL-3.0-or-later.
use crate::common::{Result, fail, home};
use std::{env, path::PathBuf, process::Command};

fn output(tool: &str, args: &[&str]) -> Result<String> {
    let out = Command::new(tool)
        .args(args)
        .output()
        .map_err(|error| format!("Cannot run {tool}: {error}"))?;
    if !out.status.success() {
        return fail(format!(
            "{tool} failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8(out.stdout)?.trim().to_owned())
}

fn icon(name: &str) -> Result<PathBuf> {
    Ok(crate::icons::path(name))
}

// A missing notification daemon must not make a successful hardware change fail.
pub(crate) fn notify_level(
    title: &str,
    message: &str,
    image: &std::path::Path,
    value: u32,
    group: &str,
) {
    use gio::glib::variant::ToVariant;
    let mut hints = std::collections::HashMap::from([
        ("transient", true.to_variant()),
        ("nox-bypass-dnd", true.to_variant()),
        ("x-canonical-private-synchronous", group.to_variant()),
        ("value", value.to_variant()),
    ]);
    if matches!(group, "volume_notif" | "microphone_notif") {
        hints.insert("nox-muted", (message == "Muted").to_variant());
    }
    if crate::notify::client::notify(title, message, &image.to_string_lossy(), hints) {
        return;
    }
    let mut command = Command::new("notify-send");
    command
        .args([
            "--transient",
            "-u",
            "low",
            "-h",
            &format!("string:x-canonical-private-synchronous:{group}"),
            "-h",
            "boolean:nox-bypass-dnd:true",
            "-i",
        ])
        .arg(image);
    command.args(["-h", &format!("int:value:{value}")]);
    if matches!(group, "volume_notif" | "microphone_notif") {
        command.args(["-h", &format!("boolean:nox-muted:{}", message == "Muted")]);
    }
    let _ = command.args([title, message]).output();
}

fn action<'a>(args: &'a [String], help: &str) -> Result<Option<&'a str>> {
    match args {
        [] => Ok(Some("get")),
        [arg] if matches!(arg.as_str(), "--help" | "-h") => {
            println!("{help}");
            Ok(None)
        }
        [arg] => Ok(Some(arg.strip_prefix("--").unwrap_or(arg))),
        _ => fail(help),
    }
}

fn mixer(mic: bool, args: &[&str]) -> Result<String> {
    let mut options = Vec::new();
    if mic {
        options.push("--default-source");
    }
    options.extend_from_slice(args);
    output("pamixer", &options)
}
pub(crate) fn mute_state(mic: bool) -> Result<bool> {
    // pamixer returns status 1 for --get-mute when the device is unmuted.
    let mut command = Command::new("pamixer");
    if mic {
        command.arg("--default-source");
    }
    let out = command.arg("--get-mute").output()?;
    match String::from_utf8(out.stdout)?.trim() {
        "true" if out.status.success() => Ok(true),
        "false" if out.status.success() || out.status.code() == Some(1) => Ok(false),
        _ => fail(format!(
            "Cannot read pamixer mute state: {}",
            String::from_utf8_lossy(&out.stderr)
        )),
    }
}
pub(crate) fn volume_state(mic: bool) -> Result<(u32, bool, &'static str)> {
    let muted = mute_state(mic)?;
    let level = mixer(mic, &["--get-volume"])?.parse()?;
    let image = if mic {
        if muted {
            "microphone-mute"
        } else {
            "microphone"
        }
    } else if muted {
        "volume-mute"
    } else if level <= 30 {
        "volume-low"
    } else if level <= 60 {
        "volume-mid"
    } else {
        "volume-high"
    };
    Ok((level, muted, image))
}

/// Move to the adjacent 5% grid point, including from external off-grid values.
pub(crate) const OUTPUT_VOLUME_MAX: u32 = 150;

pub(crate) fn stepped_level(level: u32, increase: bool, maximum: u32) -> u32 {
    if increase {
        (level / 5 * 5).saturating_add(5).min(maximum)
    } else {
        (level.div_ceil(5).saturating_sub(1) * 5).min(maximum)
    }
}

pub const VOLUME_TREE: &str = "├── get\tShow speaker volume or mute status
├── get-icon\tPrint the speaker status icon path
├── toggle\tMute or unmute speakers
├── inc\tRaise speaker volume by 5 percentage points
├── dec\tLower speaker volume by 5 percentage points
├── inc-precise\tAlias for inc (5 percentage points)
├── dec-precise\tAlias for dec (5 percentage points)
├── get-mic\tShow microphone level or mute status
├── get-mic-icon\tPrint the microphone status icon path
├── toggle-mic\tMute or unmute the microphone
├── mic-inc\tRaise microphone level by 5 percentage points
└── mic-dec\tLower microphone level by 5 percentage points";

pub fn volume(args: &[String]) -> Result<()> {
    let help = format!(
        "Usage: arch volume [ACTION]\n\narch volume\n{}",
        crate::common::align_help(VOLUME_TREE)
    );
    let Some(action) = action(args, &help)? else {
        return Ok(());
    };
    if !matches!(
        action,
        "get"
            | "get-icon"
            | "inc"
            | "dec"
            | "inc-precise"
            | "dec-precise"
            | "toggle"
            | "toggle-mic"
            | "get-mic"
            | "get-mic-icon"
            | "mic-inc"
            | "mic-dec"
    ) {
        return fail(help);
    }
    // Serialize simultaneous keyboard/scroll read-modify-write operations.
    let runtime = env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or(home()?.join(".local/state/arch/locks"));
    std::fs::create_dir_all(&runtime)?;
    let lock = std::fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(runtime.join("arch-volume.lock"))?;
    lock.lock()?;
    let mic = action.contains("mic");
    let (level, muted, image) = volume_state(mic)?;
    if matches!(action, "get-icon" | "get-mic-icon") {
        println!("{}", icon(image)?.display());
        return Ok(());
    }
    if matches!(action, "get" | "get-mic") {
        if muted {
            println!("Muted");
        } else {
            println!("{level} %");
        }
        return Ok(());
    }
    if matches!(action, "toggle" | "toggle-mic") {
        mixer(mic, &[if muted { "-u" } else { "-m" }])?;
    } else {
        let next = stepped_level(
            level,
            action.contains("inc"),
            if mic { 100 } else { OUTPUT_VOLUME_MAX },
        );
        let value = next.to_string();
        if mic {
            mixer(true, &["--set-volume", &value])?;
        } else {
            mixer(
                false,
                &[
                    "--allow-boost",
                    "--set-limit",
                    &OUTPUT_VOLUME_MAX.to_string(),
                    "--set-volume",
                    &value,
                ],
            )?;
        }
        if muted {
            mixer(mic, &["-u"])?;
        }
    }

    let (level, muted, image) = volume_state(mic)?;
    if let Ok(image) = icon(image) {
        notify_level(
            if mic { "Microphone" } else { "Volume" },
            if muted { "Muted" } else { "" },
            &image,
            level,
            if mic {
                "microphone_notif"
            } else {
                "volume_notif"
            },
        );
    }
    if !mic && !muted && level > 0 && !action.starts_with("toggle") {
        let _ = crate::workflows::execute(
            crate::workflows::lookup("sounds").expect("native sounds command"),
            &["--volume".into()],
        );
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct WifiRadio {
    soft: bool,
    hard: bool,
}

fn wifi_radios() -> Result<Vec<WifiRadio>> {
    let root = env::var_os("ARCH_RFKILL_SYSFS")
        .map(PathBuf::from)
        .unwrap_or_else(|| "/sys/class/rfkill".into());
    let mut radios = Vec::new();
    for entry in std::fs::read_dir(root)? {
        let path = entry?.path();
        if std::fs::read_to_string(path.join("type"))?.trim() != "wlan" {
            continue;
        }
        let blocked = |field| -> Result<bool> {
            match std::fs::read_to_string(path.join(field))?.trim() {
                "1" => Ok(true),
                "0" => Ok(false),
                _ => fail("Invalid kernel rfkill block state"),
            }
        };
        radios.push(WifiRadio {
            soft: blocked("soft")?,
            hard: blocked("hard")?,
        });
    }
    if radios.is_empty() {
        return fail("No Wi-Fi radio was detected");
    }
    Ok(radios)
}

pub fn airplanemode(args: &[String]) -> Result<()> {
    const HELP: &str = "Usage: arch airplanemode [--toggle | --on | --off | --status]\n--on blocks Wi-Fi radios; --off unblocks Wi-Fi radios. Bluetooth is unchanged.\n--status prints on, off, mixed, or hardware-blocked. Default: --toggle.";
    let action = match args {
        [] => "toggle",
        [flag] => flag.strip_prefix("--").unwrap_or(flag),
        _ => return fail(HELP),
    };
    if matches!(action, "help" | "-h") {
        println!("{HELP}");
        return Ok(());
    }
    if !matches!(action, "on" | "off" | "toggle" | "status" | "get") {
        return fail(HELP);
    }
    if matches!(action, "status" | "get") {
        let radios = wifi_radios()?;
        println!(
            "{}",
            if radios.iter().all(|radio| radio.soft) {
                "on"
            } else if radios.iter().any(|radio| radio.hard) {
                "hardware-blocked"
            } else if radios.iter().any(|radio| radio.soft) {
                "mixed"
            } else {
                "off"
            }
        );
        return Ok(());
    }
    // Serialize read/modify/write across simultaneous key presses.
    let home = home()?;
    let runtime = match env::var_os("XDG_RUNTIME_DIR").filter(|s| !s.is_empty()) {
        Some(path) => PathBuf::from(path),
        None => {
            let path = home.join(".local/state/arch/locks");
            crate::common::check_parents(&home, &path.join("airplanemode.lock"))?;
            std::fs::create_dir_all(&path)?;
            path
        }
    };
    let lock = std::fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(runtime.join("arch-airplanemode.lock"))?;
    lock.lock()?;
    let radios = wifi_radios()?;
    let turn_on = match action {
        "on" => true,
        "off" => false,
        _ => !radios.iter().any(|radio| radio.soft),
    };
    use std::io::Write;
    let device = env::var_os("ARCH_RFKILL_DEVICE")
        .map(PathBuf::from)
        .unwrap_or_else(|| "/dev/rfkill".into());
    // linux/rfkill.h v1: u32 index, WLAN type, CHANGE_ALL, soft, hard.
    std::fs::OpenOptions::new()
        .write(true)
        .open(device)?
        .write_all(&[0, 0, 0, 0, 1, 3, u8::from(turn_on), 0])?;
    let mut radios = wifi_radios()?;
    for _ in 0..10 {
        if radios.iter().all(|radio| radio.soft == turn_on) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        radios = wifi_radios()?;
    }
    if radios.iter().any(|radio| radio.soft != turn_on) {
        return fail("Wi-Fi software block did not reach the requested state");
    }
    if !turn_on && radios.iter().any(|radio| radio.hard) {
        return fail("Wi-Fi remains hardware-blocked; release the hardware switch");
    }
    let state = if turn_on { "on" } else { "off" };
    println!("{state}");
    let icon = if turn_on {
        crate::icons::symbolic("network-wireless-disabled-symbolic")
    } else {
        crate::icons::symbolic("network-wireless-symbolic")
    };
    let body = if turn_on {
        "On — Wi-Fi blocked"
    } else {
        "Off — Wi-Fi unblocked"
    };
    if !crate::notify::client::notify(
        "Airplane mode",
        body,
        icon,
        std::collections::HashMap::new(),
    ) {
        let _ = Command::new("notify-send")
            .args(["-u", "low", "-i", icon, "Airplane mode", body])
            .output();
    }
    Ok(())
}

#[cfg(test)]
mod volume_tests {
    use super::*;
    #[test]
    fn adjacent_grid_steps_are_bounded_and_directional() {
        for level in 0..=100 {
            let up = stepped_level(level, true, 100);
            let down = stepped_level(level, false, 100);
            assert!(up <= 100 && up.is_multiple_of(5) && up >= level);
            assert!(down.is_multiple_of(5) && down <= level);
            if level < 100 {
                assert!(up > level);
            }
            if level > 0 {
                assert!(down < level);
            }
        }
        assert_eq!(stepped_level(42, true, 100), 45);
        assert_eq!(stepped_level(42, false, 100), 40);
        assert_eq!(stepped_level(150, true, 100), 100);
        assert_eq!(stepped_level(150, false, 100), 100);
        assert_eq!(stepped_level(100, true, OUTPUT_VOLUME_MAX), 105);
        assert_eq!(stepped_level(147, true, OUTPUT_VOLUME_MAX), 150);
        assert_eq!(stepped_level(150, true, OUTPUT_VOLUME_MAX), 150);
        assert_eq!(stepped_level(150, false, OUTPUT_VOLUME_MAX), 145);
    }
}
