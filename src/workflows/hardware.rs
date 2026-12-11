//! Native device and desktop appearance controls, derived from KoolDots (GPLv3).
use super::runtime::*;
use crate::common::{Result, fail};
use serde_json::json;
use std::{env, fs, path::PathBuf, process::Child};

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
    crate::brightness::keyboard::control(action)
}

const POWER: &str = "org.freedesktop.UPower.PowerProfiles";
const POWER_PATH: &str = "/org/freedesktop/UPower/PowerProfiles";
const UPOWER: &str = "org.freedesktop.UPower";
const DEVICE: &str = "org.freedesktop.UPower.Device";
const BATTERY_PATH: &str = "/org/freedesktop/UPower/devices/DisplayDevice";

fn profiles(bus: &gio::DBusConnection) -> Result<gio::glib::VariantDict> {
    crate::bus::properties(bus, POWER, POWER_PATH, POWER)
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
    use gio::glib::variant::ToVariant;
    let bus = crate::bus::connect(gio::BusType::System)?;
    let props = profiles(&bus)?;
    let current = props
        .lookup::<String>("ActiveProfile")?
        .ok_or("No active power profile")?;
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
                if props.lookup_value("Profiles", None).is_some_and(|list| {
                    list.iter().any(|item| {
                        gio::glib::VariantDict::new(Some(&item))
                            .lookup::<String>("Profile")
                            .ok()
                            .flatten()
                            .as_deref()
                            == Some("performance")
                    })
                }) =>
            {
                "performance"
            }
            _ => "power-saver",
        }
    };
    crate::bus::call(
        &bus,
        POWER,
        POWER_PATH,
        "org.freedesktop.DBus.Properties",
        "Set",
        Some(&(POWER, "ActiveProfile", next.to_variant()).to_variant()),
    )?;
    notify("Power mode", next);
    Ok(())
}

fn battery_json(bus: &gio::DBusConnection) -> Result<serde_json::Value> {
    let d = crate::bus::properties(bus, UPOWER, BATTERY_PATH, DEVICE)?;
    if d.lookup::<u32>("Type")? != Some(2) || d.lookup::<bool>("IsPresent")? != Some(true) {
        return Ok(json!({"text":""}));
    }
    let capacity = d
        .lookup::<f64>("Percentage")?
        .unwrap_or_default()
        .round()
        .clamp(0., 100.) as usize;
    let state = d.lookup::<u32>("State")?.unwrap_or_default();
    let (class, label, time) = match state {
        1 => (
            "charging",
            "Charging",
            d.lookup::<i64>("TimeToFull")?.unwrap_or(0),
        ),
        4 => ("full", "Full", 0),
        5 => ("plugged", "Plugged", 0),
        3 => ("empty", "Empty", 0),
        2 | 6 => (
            "discharging",
            "On battery",
            d.lookup::<i64>("TimeToEmpty")?.unwrap_or(0),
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
    let profile = profiles(bus)
        .ok()
        .and_then(|p| p.lookup::<String>("ActiveProfile").ok().flatten())
        .unwrap_or_else(|| "Unavailable".into());
    let duration = if time > 0 {
        format!(" · {} h {} min", time / 3600, time / 60 % 60)
    } else {
        String::new()
    };
    Ok(
        json!({"text":format!("{icon} {capacity}%"),"class":classes,"tooltip":format!("{label}{duration} · {:.1} W\rPower mode: {profile}\rClick to switch power mode",d.lookup::<f64>("EnergyRate")?.unwrap_or_default())}),
    )
}
pub fn battery(args: &[String]) -> Result<()> {
    let bus = crate::bus::connect(gio::BusType::System)?;
    if args.is_empty() {
        if let Ok(value) = battery_json(&bus) {
            println!("{value}");
        }
        return Ok(());
    }
    if args != ["--watch"] {
        return fail("Usage: arch waybar-battery [--watch]");
    }
    let update = {
        let bus = bus.clone();
        move || {
            println!(
                "{}",
                battery_json(&bus).unwrap_or_else(|_| json!({"text":""}))
            )
        }
    };
    let _battery =
        crate::bus::watch_properties(&bus, Some(UPOWER), BATTERY_PATH, DEVICE, update.clone());
    let _profile =
        crate::bus::watch_properties(&bus, Some(POWER), POWER_PATH, POWER, update.clone());
    let refresh = update.clone();
    let _owners = crate::bus::watch_owners(&bus, move |name| {
        if name == POWER || name == UPOWER {
            refresh();
        }
    });
    update();
    gio::glib::MainLoop::new(None, false).run();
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
        hypr_command(&["reload"])?;
        own(&["wallpaperdaemon"])?;
        own(&["refresh"])?;
    }
    notify("Game mode", if on { "Enabled" } else { "Disabled" });
    Ok(())
}
pub fn sound(args: &[String]) -> Result<()> {
    let (tool, path) = sound_player(args)?;
    launch(tool, &[path.to_str().ok_or("Invalid sound path")?])
}

pub fn start_sound(args: &[String]) -> Result<Child> {
    let (tool, path) = sound_player(args)?;
    spawn(tool, &[path.to_str().ok_or("Invalid sound path")?])
}

fn sound_player(args: &[String]) -> Result<(&'static str, PathBuf)> {
    let action = action(
        args,
        "volume",
        &["screenshot", "volume", "error", "notification"],
    )?;
    let stem = match action {
        "screenshot" => "screen-capture",
        "error" => "dialog-error",
        "notification" => "dialog-information",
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
            return Ok((tool, path.clone()));
        }
    }
    fail("No sound player is installed")
}
