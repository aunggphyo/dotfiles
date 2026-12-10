//! Native device and desktop appearance controls, derived from KoolDots (GPLv3).
use super::runtime::*;
use crate::common::{Result, fail};
use serde_json::json;
use std::{env, fs};

pub fn touchpad(args: &[String]) -> Result<()> {
    let action = action(args, "toggle", &["toggle", "on", "off", "status", "get"])?;
    let mut name = env::var("TOUCHPAD_DEVICE").unwrap_or_default();
    if name.is_empty() {
        let re = regex_lite::Regex::new(
            r#"(?m)^\s*(?:TOUCHPAD_DEVICE|Touchpad_Device|touchpad_device)\s*=\s*["']([^"']+)["']"#,
        )?;
        for found in re.captures_iter(&text(config()?.join("hypr/user_configs/user_laptops.lua"))) {
            name = found[1].to_owned()
        }
    }
    if name.is_empty() {
        let devices = hypr(&["devices"])?;
        name = array(&devices["mice"])
            .iter()
            .find_map(|d| {
                let n = strv(d, "name");
                ["touchpad", "trackpad", "glidepoint"]
                    .iter()
                    .any(|s| n.to_lowercase().contains(s))
                    .then(|| n.to_owned())
            })
            .unwrap_or_default();
    }
    if name.is_empty() {
        return fail("No touchpad was detected");
    }
    let path = runtime()?.join("touchpad.status");
    let current = text(&path).trim() != "false";
    if matches!(action, "status" | "get") {
        println!("{}", if current { "on" } else { "off" });
        return Ok(());
    }
    let enabled = match action {
        "on" => true,
        "off" => false,
        _ => !current,
    };
    eval(&format!(
        "hl.device({{ name = {}, enabled = {enabled} }})",
        lua(&name)
    ))?;
    save(path, format!("{enabled}\n"))?;
    notify("Touchpad", if enabled { "Enabled" } else { "Disabled" });
    Ok(())
}

pub fn keyboard_light(args: &[String]) -> Result<()> {
    let action = action(args, "get", &["get", "inc", "dec", "cycle", "toggle"])?;
    let device = env::var("KBD_BACKLIGHT_DEVICE")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| {
            output("brightnessctl", &["--list"]).ok().and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("Device ") && l.contains("kbd_backlight"))
                    .and_then(|l| l.split('\'').nth(1))
                    .map(str::to_owned)
            })
        })
        .unwrap_or_else(|| "asus::kbd_backlight".into());
    let names = ["off", "low", "med", "high"];
    let asus = || -> Option<usize> {
        let out = output("asusctl", &["leds", "get"]).ok()?;
        let value = out
            .lines()
            .find(|l| l.contains("Current keyboard led brightness"))?
            .split_once(':')?
            .1
            .trim()
            .to_lowercase();
        names.iter().position(|s| *s == value)
    };
    let current_asus = if device == "asus::kbd_backlight" {
        asus()
    } else {
        None
    };
    let (current, max) = if let Some(level) = current_asus {
        (level as u64, 3)
    } else {
        (
            output("brightnessctl", &["-d", &device, "get"])?
                .trim()
                .parse::<u64>()?,
            output("brightnessctl", &["-d", &device, "max"])?
                .trim()
                .parse::<u64>()?,
        )
    };
    if max == 0 || current > max {
        return fail("Invalid keyboard backlight levels");
    }
    if action == "get" {
        println!("{}%", (current * 100 + max / 2) / max);
        return Ok(());
    }
    let step = if max <= 10 { 1 } else { max.div_ceil(10) };
    let next = match action {
        "inc" => current.saturating_add(step).min(max),
        "dec" => current.saturating_sub(step),
        _ => {
            if current == max {
                0
            } else {
                current.saturating_add(step).min(max)
            }
        }
    };
    if current_asus.is_some() {
        run("asusctl", &["leds", "set", names[next as usize]])?
    } else {
        run(
            "brightnessctl",
            &["-q", "-d", &device, "set", &next.to_string()],
        )?
    }
    notify("Keyboard backlight", &format!("Level {next} of {max}"));
    Ok(())
}

pub fn power_profile(args: &[String]) -> Result<()> {
    let action = action(
        args,
        "toggle",
        &[
            "toggle",
            "get",
            "status",
            "power-saver",
            "balanced",
            "performance",
        ],
    )?;
    let _lock = lock("power-profile")?;
    let current = output("powerprofilesctl", &["get"])?;
    if matches!(action, "get" | "status") {
        println!("{current}");
        return Ok(());
    }
    let next = if action != "toggle" {
        action
    } else {
        match current.trim() {
            "power-saver" => "balanced",
            "balanced"
                if output("powerprofilesctl", &["list"])?.lines().any(|l| {
                    l.trim_start_matches([' ', '*', '\t'])
                        .starts_with("performance:")
                }) =>
            {
                "performance"
            }
            _ => "power-saver",
        }
    };
    run("powerprofilesctl", &["set", next])?;
    notify("Power mode", next);
    Ok(())
}

pub fn battery() -> Result<()> {
    let Ok(out) = output(
        "busctl",
        &[
            "--system",
            "--json=short",
            "call",
            "org.freedesktop.UPower",
            "/org/freedesktop/UPower/devices/DisplayDevice",
            "org.freedesktop.DBus.Properties",
            "GetAll",
            "s",
            "org.freedesktop.UPower.Device",
        ],
    ) else {
        return Ok(());
    };
    let data: serde_json::Value = serde_json::from_str(&out)?;
    let d = &data["data"][0];
    if d["Type"]["data"] != 2 || d["IsPresent"]["data"] != true {
        return Ok(());
    }
    let capacity = d["Percentage"]["data"]
        .as_f64()
        .unwrap_or(0.)
        .round()
        .clamp(0., 100.) as usize;
    let state = d["State"]["data"].as_u64().unwrap_or(0);
    let (class, label, time) = match state {
        1 => (
            "charging",
            "Charging",
            d["TimeToFull"]["data"].as_u64().unwrap_or(0),
        ),
        4 => ("full", "Full", 0),
        5 => ("plugged", "Plugged", 0),
        3 => ("empty", "Empty", 0),
        2 | 6 => (
            "discharging",
            "On battery",
            d["TimeToEmpty"]["data"].as_u64().unwrap_or(0),
        ),
        _ => ("unknown", "Battery", 0),
    };
    let icons = ["󰂎", "󰁺", "󰁻", "󰁼", "󰁽", "󰁾", "󰁿", "󰂀", "󰂁", "󰂂", "󰁹"];
    let icon = match state {
        1 => "󰂄",
        5 => "󱘖",
        _ => icons[capacity / 10],
    };
    let mut classes = vec![class];
    if capacity <= 15 {
        classes.push("critical")
    } else if capacity <= 30 {
        classes.push("warning")
    } else if capacity >= 95 {
        classes.push("good")
    }
    let profile = output("powerprofilesctl", &["get"]).unwrap_or_else(|_| "Unavailable".into());
    let duration = if time > 0 {
        format!(" · {} h {} min", time / 3600, time / 60 % 60)
    } else {
        String::new()
    };
    println!(
        "{}",
        json!({"text":format!("{icon} {capacity}%"),"class":classes,"tooltip":format!("{label}{duration} · {:.1} W\rPower mode: {profile}\rClick to switch power mode",d["EnergyRate"]["data"].as_f64().unwrap_or(0.))})
    );
    Ok(())
}

pub fn nightlight(args: &[String]) -> Result<()> {
    let action = action(args, "toggle", &["on", "off", "toggle", "status", "init"])?;
    let path = cache()?.join(".hyprsunset_state");
    let saved = text(&path).trim() == "on";
    let running = status("pgrep", &["-x", "hyprsunset"]);
    if action == "status" {
        let on = saved && running;
        println!(
            "{}",
            json!({"text":if on{"🌇"}else{"☀"},"class":if on{"on"}else{"off"},"tooltip":if on{"Night light on"}else{"Night light off"}})
        );
        return Ok(());
    }
    let on = match action {
        "on" => true,
        "off" => false,
        "init" => saved,
        _ => !(saved || running),
    };
    if on {
        let temp = env::var("HYPRSUNSET_TEMP").unwrap_or_else(|_| "4500".into());
        let kelvin: u32 = temp.parse()?;
        if !(1000..=20000).contains(&kelvin) {
            return fail("Invalid color temperature");
        }
        if !(running && status("hyprctl", &["hyprsunset", "temperature", &temp])) {
            let _ = run("pkill", &["-x", "hyprsunset"]);
            launch("hyprsunset", &["-t", &temp])?;
        }
    } else {
        if running {
            let _ = run("hyprctl", &["hyprsunset", "identity"]);
            run("pkill", &["-x", "hyprsunset"])?;
        }
    }
    save(path, if on { "on\n" } else { "off\n" })?;
    let _ = run("pkill", &["-RTMIN+9", "waybar"]);
    if action != "init" {
        notify("Night light", if on { "Enabled" } else { "Disabled" })
    }
    Ok(())
}

pub fn blur(args: &[String]) -> Result<()> {
    let action = action(
        args,
        "toggle",
        &[
            "toggle", "inc", "dec", "on", "off", "low", "medium", "med", "normal", "high", "ultra",
            "max", "0", "1", "2", "3", "4",
        ],
    )?;
    let _lock = lock("blur")?;
    let enabled = hypr(&["getoption", "decoration:blur:enabled"])?["bool"]
        .as_bool()
        .unwrap_or(false);
    let passes = hypr(&["getoption", "decoration:blur:passes"])?["int"]
        .as_u64()
        .unwrap_or(0)
        .min(4) as usize;
    let current = if enabled { passes } else { 0 };
    let level = match action {
        "inc" => (current + 1).min(4),
        "dec" => current.saturating_sub(1),
        "on" | "medium" | "med" | "normal" | "2" => 2,
        "off" | "0" => 0,
        "low" | "1" => 1,
        "high" | "3" => 3,
        "ultra" | "max" | "4" => 4,
        _ => (current + 1) % 5,
    };
    eval(&format!(
        "hl.config({{ decoration = {{ blur = {{ enabled = {}, size = {}, passes = {level}, ignore_opacity = true, xray = false, new_optimizations = true }} }} }})",
        level > 0,
        [0, 3, 6, 8, 10][level]
    ))?;
    notify("Blur", ["Off", "Low", "Medium", "High", "Ultra"][level]);
    Ok(())
}
pub fn opacity(args: &[String]) -> Result<()> {
    if args.len() > 1 {
        return fail("Only one opacity action is allowed");
    }
    let action = args
        .first()
        .map(String::as_str)
        .unwrap_or("toggle")
        .trim_start_matches("--");
    let _lock = lock("opacity")?;
    let current = output("hyprctl", &["getprop", "active", "opacity"])
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
        .unwrap_or(1.);
    let target = match action {
        "inc" => current + 0.05,
        "dec" => current - 0.05,
        "toggle" => {
            if current >= 0.98 {
                0.85
            } else if current >= 0.8 {
                0.7
            } else if current >= 0.65 {
                0.5
            } else {
                1.
            }
        }
        _ => {
            let n = action.trim_end_matches('%').parse::<f64>()?;
            if n > 1. { n / 100. } else { n }
        }
    };
    if !target.is_finite() {
        return fail("Invalid opacity");
    };
    let target = target.clamp(0.2, 1.);
    eval(&format!(
        "hl.dispatch(hl.dsp.window.set_prop({{ prop = 'opacity', value = '{target:.2} {target:.2}' }}))"
    ))?;
    eval(&format!(
        "hl.dispatch(hl.dsp.window.set_prop({{ prop = 'opaque', value = '{}' }}))",
        target >= 0.99
    ))?;
    eval(&format!(
        "hl.config({{ decoration = {{ active_opacity = {target:.2} }} }})"
    ))?;
    notify("Opacity", &format!("{:.0}%", target * 100.));
    Ok(())
}
pub fn gamemode(args: &[String]) -> Result<()> {
    let a = action(args, "toggle", &["on", "off", "toggle"])?;
    let _lock = lock("gamemode")?;
    let animations = hypr(&["getoption", "animations:enabled"])?["bool"]
        .as_bool()
        .ok_or("Missing animation state")?;
    let on = match a {
        "on" => true,
        "off" => false,
        _ => animations,
    };
    if on {
        eval(
            "hl.config({ animations = { enabled = false }, decoration = { shadow = { enabled = false }, blur = { enabled = false }, rounding = 0 }, general = { gaps_in = 0, gaps_out = 0, border_size = 1 } })",
        )?;
        eval(
            "hl.window_rule({ name = 'gamemode-opacity', match = { class = '.*' }, opacity = 1.0 })",
        )?;
        let _ = run(super::wallpaper::backend(), &["kill"]);
    } else {
        run("hyprctl", &["reload"])?;
        own(&["wallpaperdaemon"])?;
        own(&["refresh"])?;
    }
    notify("Game mode", if on { "Enabled" } else { "Disabled" });
    Ok(())
}
pub fn sound(args: &[String]) -> Result<()> {
    let action = action(args, "volume", &["screenshot", "volume", "error"])?;
    let stem = match action {
        "screenshot" => "screen-capture",
        "error" => "dialog-error",
        _ => "audio-volume-change",
    };
    let mut paths = vec![config()?.join(format!("hypr/sounds/{action}.ogg"))];
    for base in [
        crate::common::home()?.join(".local/share/sounds"),
        std::path::PathBuf::from("/usr/share/sounds"),
        std::path::PathBuf::from("/run/current-system/sw/share/sounds"),
    ] {
        let theme = base.join("freedesktop");
        let inherited = text(theme.join("index.theme"))
            .lines()
            .find_map(|l| l.strip_prefix("Inherits="))
            .unwrap_or("")
            .to_owned();
        for dir in [theme.join("stereo"), base.join(inherited).join("stereo")] {
            if let Ok(files) = fs::read_dir(dir) {
                paths.extend(
                    files
                        .filter_map(|e| e.ok())
                        .map(|e| e.path())
                        .filter(|p| p.file_stem().is_some_and(|s| s == stem)),
                );
            }
        }
    }
    let path = paths
        .iter()
        .find(|p| p.is_file())
        .ok_or("No sound file found")?;
    for tool in ["paplay", "pw-play", "aplay"] {
        if exists(tool) {
            launch(tool, &[path.to_str().ok_or("Invalid sound path")?])?;
            return Ok(());
        }
    }
    fail("No sound player is installed")
}
