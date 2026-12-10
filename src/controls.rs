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
    Ok(env::var_os("XDG_CONFIG_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or(home()?.join(".config"))
        .join("swaync/icons")
        .join(format!("{name}.png")))
}

// A missing notification daemon must not make a successful hardware change fail.
fn notify(title: &str, message: &str, image: &str, value: Option<u32>, group: &str) {
    let Ok(image) = icon(image) else {
        return;
    };
    let mut command = Command::new("notify-send");
    command
        .args([
            "-e",
            "-u",
            "low",
            "-h",
            &format!("string:x-canonical-private-synchronous:{group}"),
            "-h",
            "boolean:SWAYNC_BYPASS_DND:true",
            "-i",
        ])
        .arg(image);
    if let Some(value) = value {
        command.args(["-h", &format!("int:value:{value}")]);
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

fn brightness_level(text: &str) -> Result<u32> {
    let value: u32 = text
        .lines()
        .next()
        .and_then(|line| line.split(',').nth(3))
        .and_then(|value| value.strip_suffix('%'))
        .ok_or("Invalid brightnessctl output")?
        .parse()?;
    if value > 100 {
        return fail("Brightness percentage is out of range");
    }
    Ok(value)
}

pub fn brightness(args: &[String]) -> Result<()> {
    const HELP: &str = "Usage: arch brightness [get|inc|dec]";
    let Some(action) = action(args, HELP)? else {
        return Ok(());
    };
    if !matches!(action, "get" | "inc" | "dec") {
        return fail(HELP);
    }
    let current = brightness_level(&output("brightnessctl", &["-m"])?)?;
    if action == "get" {
        println!("{current}");
        return Ok(());
    }
    let next = if action == "inc" {
        current.saturating_add(10)
    } else {
        current.saturating_sub(10)
    }
    .clamp(5, 100);
    output("brightnessctl", &["set", &format!("{next}%")])?;
    let actual = brightness_level(&output("brightnessctl", &["-m"])?)?;
    let image = format!("brightness-{}", actual.clamp(1, 100).div_ceil(20) * 20);
    notify(
        "Screen",
        &format!("Brightness: {actual}%"),
        &image,
        Some(actual),
        "brightness_notif",
    );
    Ok(())
}

fn mixer(mic: bool, args: &[&str]) -> Result<String> {
    let mut options = Vec::new();
    if mic {
        options.push("--default-source");
    }
    options.extend_from_slice(args);
    output("pamixer", &options)
}
fn mute_state(mic: bool) -> Result<bool> {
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
fn volume_state(mic: bool) -> Result<(u32, bool, &'static str)> {
    let muted = mute_state(mic)?;
    let level = mixer(mic, &["--get-volume"])?.parse()?;
    let image = if mic {
        if muted || level == 0 {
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

pub fn volume(args: &[String]) -> Result<()> {
    const HELP: &str = "Usage: arch volume [get|get-icon|inc|dec|inc-precise|dec-precise|toggle|toggle-mic|get-mic|get-mic-icon|mic-inc|mic-dec]";
    let Some(action) = action(args, HELP)? else {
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
        return fail(HELP);
    }
    let mic = action.contains("mic");
    let (level, muted, image) = volume_state(mic)?;
    if matches!(action, "get-icon" | "get-mic-icon") {
        println!("{}", icon(image)?.display());
        return Ok(());
    }
    if matches!(action, "get" | "get-mic") {
        if muted || level == 0 {
            println!("Muted");
        } else {
            println!("{level} %");
        }
        return Ok(());
    }
    if matches!(action, "toggle" | "toggle-mic") {
        mixer(mic, &[if muted { "-u" } else { "-m" }])?;
    } else if muted {
        mixer(mic, &["-u"])?;
    } else {
        let amount = if action.ends_with("precise") {
            "1"
        } else {
            "5"
        };
        let mut options = vec![if action.contains("inc") { "-i" } else { "-d" }, amount];
        if !mic && action.contains("inc") {
            options.extend(["--allow-boost", "--set-limit", "150"]);
        }
        mixer(mic, &options)?;
    }
    let (level, muted, image) = volume_state(mic)?;
    let message = if muted || level == 0 {
        "Muted".to_owned()
    } else {
        format!("{level}%")
    };
    notify(
        if mic { "Microphone" } else { "Volume" },
        &message,
        image,
        (!muted).then_some(level),
        "volume_notif",
    );
    if !mic && !muted && level > 0 && !action.starts_with("toggle") {
        let _ = crate::workflows::execute(
            crate::workflows::lookup("sounds").expect("native sounds command"),
            &["--volume".into()],
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn brightness_rejects_invalid_hardware_responses() {
        assert_eq!(
            brightness_level("intel_backlight,backlight,50,5%,1000").unwrap(),
            5
        );
        for text in [
            "",
            "device,backlight,1,101%,100",
            "device,backlight,1,bad,100",
        ] {
            assert!(brightness_level(text).is_err());
        }
    }
}

#[derive(Clone, Copy)]
struct WifiRadio {
    soft: bool,
    hard: bool,
}

fn wifi_radios() -> Result<Vec<WifiRadio>> {
    let text = output("rfkill", &["--json", "--output", "TYPE,SOFT,HARD"])?;
    let data: serde_json::Value = serde_json::from_str(&text)?;
    let devices = data["rfkilldevices"]
        .as_array()
        .ok_or("Invalid rfkill device list")?;
    let blocked = |value: &serde_json::Value| -> Result<bool> {
        match value.as_str() {
            Some("blocked") => Ok(true),
            Some("unblocked") => Ok(false),
            _ => match value.as_bool() {
                Some(value) => Ok(value),
                None => fail("Invalid rfkill block state"),
            },
        }
    };
    let radios: Vec<_> = devices
        .iter()
        .filter(|device| matches!(device["type"].as_str(), Some("wlan" | "wifi")))
        .map(|device| {
            Ok(WifiRadio {
                soft: blocked(&device["soft"])?,
                hard: blocked(&device["hard"])?,
            })
        })
        .collect::<Result<_>>()?;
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
    output(
        "rfkill",
        &[if turn_on { "block" } else { "unblock" }, "wifi"],
    )?;
    let radios = wifi_radios()?;
    if radios.iter().any(|radio| radio.soft != turn_on) {
        return fail("Wi-Fi software block did not reach the requested state");
    }
    if !turn_on && radios.iter().any(|radio| radio.hard) {
        return fail("Wi-Fi remains hardware-blocked; release the hardware switch");
    }
    let state = if turn_on { "on" } else { "off" };
    println!("{state}");
    let _ = Command::new("notify-send")
        .args([
            "-e",
            "-u",
            "low",
            "-i",
            "network-wireless-symbolic",
            "Airplane mode",
            if turn_on {
                "On — Wi-Fi blocked"
            } else {
                "Off — Wi-Fi unblocked"
            },
        ])
        .output();
    Ok(())
}
