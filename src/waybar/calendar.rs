//! On-demand calendar launcher, Gregorian grid and targeted installation.
use crate::common::{Result, fail, home, repo};
use serde_json::{Value, json};
use std::os::{fd::AsRawFd, unix::process::CommandExt};
use std::{
    env, fs,
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

fn config() -> Result<PathBuf> {
    Ok(env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or(home()?.join(".config")))
}

fn waybar_directory(config: &std::path::Path) -> PathBuf {
    let current = config.join("waybar");
    let legacy = config.join("hypr/waybar");
    if !current.join("modules").is_file() && legacy.join("modules").is_file() {
        legacy
    } else {
        current
    }
}

fn days(year: i32, month: i32) -> i32 {
    match month {
        1 => {
            if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) {
                29
            } else {
                28
            }
        }
        3 | 5 | 8 | 10 => 30,
        _ => 31,
    }
}
fn normalize(year: i32, month: i32) -> (i32, i32) {
    (year + month.div_euclid(12), month.rem_euclid(12))
}
fn grid(year: i32, month: i32) -> Value {
    let (year, month) = normalize(year, month);
    // Gregorian days before this month; January 1, 1 was a Monday.
    let y = i64::from(year) - 1;
    let prior = 365 * y + y.div_euclid(4) - y.div_euclid(100)
        + y.div_euclid(400)
        + (0..month).map(|m| i64::from(days(year, m))).sum::<i64>();
    let mut d = 1 - prior.rem_euclid(7) as i32;
    let (mut cy, mut cm) = (year, month);
    if d <= 0 {
        (cy, cm) = normalize(cy, cm - 1);
        d += days(cy, cm);
    }
    let cells: Vec<_> = (0..42)
        .map(|_| {
            let cell = [cy, cm, d];
            d += 1;
            if d > days(cy, cm) {
                d = 1;
                (cy, cm) = normalize(cy, cm + 1);
            }
            cell
        })
        .collect();
    json!({"year": year, "month": month, "cells": cells})
}
fn number(v: &Value, key: &str) -> Result<f64> {
    v[key]
        .as_f64()
        .ok_or_else(|| format!("Missing numeric {key}").into())
}
pub(crate) fn placement(monitors: &Value, cursor: &Value, layers: &Value) -> Result<(String, i64)> {
    let (cx, cy) = (number(cursor, "x")?, number(cursor, "y")?);
    for m in monitors.as_array().ok_or("Invalid monitor list")? {
        let (x, y, scale) = (number(m, "x")?, number(m, "y")?, number(m, "scale")?);
        if scale <= 0.0 {
            return fail("Invalid monitor scale");
        }
        let (mut w, mut h) = (number(m, "width")?, number(m, "height")?);
        if m["transform"].as_i64().unwrap_or(0) % 2 != 0 {
            std::mem::swap(&mut w, &mut h);
        }
        if cx < x || cx >= x + w / scale || cy < y || cy >= y + h / scale {
            continue;
        }
        let name = m["name"].as_str().ok_or("Missing monitor name")?;
        let bar = layers[name]["levels"]
            .as_object()
            .into_iter()
            .flat_map(|o| o.values())
            .filter_map(Value::as_array)
            .flatten()
            .filter(|b| {
                b["namespace"] == "waybar"
                    && b["w"].as_f64().unwrap_or(0.) > b["h"].as_f64().unwrap_or(0.)
                    && b["y"]
                        .as_f64()
                        .is_some_and(|by| by >= y && by - y < h / scale / 2.)
            })
            .min_by(|a, b| {
                a["y"]
                    .as_f64()
                    .unwrap()
                    .total_cmp(&b["y"].as_f64().unwrap())
            })
            .ok_or("No top Waybar found on the clicked monitor")?;
        return Ok((
            name.into(),
            (number(bar, "y")? - y + number(bar, "h")? + 8.).round() as i64,
        ));
    }
    fail("No monitor under the pointer")
}
pub fn main(args: &[String]) -> Result<()> {
    if matches!(args, [flag] if flag == "--help" || flag == "-h") {
        println!("Usage: arch calendar [grid YEAR ZERO_BASED_MONTH]");
        return Ok(());
    }
    if args.first().is_some_and(|a| a == "grid") && args.len() == 3 {
        let year: i32 = args[1].parse()?;
        let month: i32 = args[2].parse()?;
        if !(100..=9998).contains(&year) || !(-12..=23).contains(&month) {
            return fail("Calendar date out of range");
        }
        println!("{}", grid(year, month));
        return Ok(());
    }
    if !args.is_empty() {
        return fail("Usage: arch calendar [grid YEAR ZERO_BASED_MONTH]");
    }
    let exe = env::current_exe()?;
    let config = config()?;
    let shell = if exe.starts_with(repo().join("target")) {
        repo().join(".config/waybar/calendar")
    } else {
        let calendar = config.join("waybar/calendar");
        let legacy = config.join("quickshell/waybar_calendar");
        if !calendar.join("shell.qml").is_file() && legacy.join("shell.qml").is_file() {
            legacy
        } else {
            calendar
        }
    };
    if !shell.join("shell.qml").is_file() {
        return fail("Calendar QML is missing; run arch install --calendar");
    }
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(PathBuf::from(env::var("XDG_RUNTIME_DIR")?).join("waybar-calendar.lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            let [monitors, cursor, layers] = crate::workflows::runtime::popup_geometry()?;
            let (screen, top) = placement(&monitors, &cursor, &layers)?;
            let left = 0;
            for _ in 0..20 {
                if Command::new("timeout")
                    .args(["2", "quickshell", "-p"])
                    .arg(&shell)
                    .args([
                        "ipc",
                        "call",
                        "calendar",
                        "toggle",
                        &screen,
                        &top.to_string(),
                        &left.to_string(),
                    ])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()?
                    .success()
                {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
            return Ok(());
        }
        Err(e) => return Err(e.into()),
    }
    let [monitors, cursor, layers] = crate::workflows::runtime::popup_geometry()?;
    let (screen, top) = placement(&monitors, &cursor, &layers)?;
    // Keep the flock alive after exec, for exactly the Quickshell lifetime.
    unsafe extern "C" {
        fn fcntl(fd: i32, cmd: i32, ...) -> i32;
    }
    // SAFETY: valid owned fd; Linux F_SETFD (2) with flags 0 clears CLOEXEC.
    if unsafe { fcntl(lock.as_raw_fd(), 2, 0) } == -1 {
        return Err(std::io::Error::last_os_error().into());
    }
    Err(Command::new("quickshell")
        .args(["-n", "-p"])
        .arg(shell)
        .env("CALENDAR_EXECUTABLE", exe)
        .env("CALENDAR_STYLE", waybar_directory(&config).join("style.css"))
        .env("CALENDAR_SCREEN", screen)
        .env("CALENDAR_TOP", top.to_string())
        .env("QT_QPA_PLATFORM", "wayland")
        .exec()
        .into())
}
pub fn install(args: &[String]) -> Result<()> {
    if matches!(args, [flag] if flag == "--help" || flag == "-h") {
        println!("Usage: arch install --calendar [--config-dir PATH]");
        return Ok(());
    }
    let config = match args {
        [] => config()?,
        [flag, path] if flag == "--config-dir" => PathBuf::from(path),
        _ => return fail("Usage: arch install --calendar [--config-dir PATH]"),
    }
    .canonicalize()?;
    let executable = home()?.join(crate::desktop::INSTALL_PATH);
    install_at(&config, &executable)
}

fn install_at(config: &std::path::Path, executable: &std::path::Path) -> Result<()> {
    let waybar = waybar_directory(config);
    let calendar = config.join("waybar/calendar");
    let bundled = repo().join(".config/waybar/calendar");
    let mut modules: Value = serde_json::from_slice(&fs::read(waybar.join("modules"))?)?;
    if !modules["clock"].is_object() {
        return fail("Expected clock module");
    }
    // Single quotes protect spaces and shell metacharacters in home/config paths.
    let quote = |p: &std::path::Path| format!("'{}'", p.to_string_lossy().replace('\'', "'\\''"));
    modules["clock"]["on-click"] = json!(format!(
        "XDG_CONFIG_HOME={} {} calendar",
        quote(config),
        quote(executable)
    ));
    modules["clock"]["format-alt-click"] = json!("click-right");
    let mut css = fs::read_to_string(waybar.join("style.css"))?;
    let start = "/* BEGIN waybar-calendar palette */";
    let end = "/* END waybar-calendar palette */";
    if let Some(a) = css.find(start) {
        let b = css[a..].find(end).ok_or("Unterminated calendar palette")? + a + end.len();
        css.replace_range(
            a..b,
            include_str!("../../.config/waybar/calendar/calendar_palette.css").trim_end(),
        );
    } else {
        css.push('\n');
        css.push_str(include_str!(
            "../../.config/waybar/calendar/calendar_palette.css"
        ));
    }
    let mut rules = fs::read_to_string(config.join("hypr/user_configs/user_layer_rules.lua"))?;
    if !rules.contains("local apply_layer_rule =") {
        return fail("Expected existing Lua layer-rule helper");
    }
    if !rules.contains("name = \"waybar-calendar\"") {
        rules.push_str(include_str!(
            "../../.config/waybar/calendar/calendar_rule.lua"
        ));
    }
    let mut edits = vec![
        (
            waybar.join("modules"),
            serde_json::to_vec_pretty(&modules)?,
        ),
        (waybar.join("style.css"), css.into_bytes()),
        (
            config.join("hypr/user_configs/user_layer_rules.lua"),
            rules.into_bytes(),
        ),
    ];
    for name in [
        "shell.qml",
        "calendar.js",
        "PopupTheme.qml",
        "LucideIcon.qml",
        "lucide.js",
    ] {
        let destination = calendar.join(name);
        let contents = fs::read(bundled.join(name))?;
        if fs::read(&destination).ok().as_ref() != Some(&contents) {
            edits.push((destination, contents));
        }
    }
    let defaults = "quickshell/shared/popup_defaults.json";
    if !config.join(defaults).is_file() {
        edits.push((
            config.join(defaults),
            fs::read(repo().join(".config").join(defaults))?,
        ));
    }
    edits.push((executable.to_path_buf(), fs::read(env::current_exe()?)?));
    let backup = config.join("calendar-backups").join(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)?
            .as_nanos()
            .to_string(),
    );
    fs::create_dir_all(&backup)?;
    for (path, _) in &edits {
        if path.exists() {
            let saved = backup.join(if path == executable {
                PathBuf::from("arch")
            } else {
                path.strip_prefix(config)?.to_path_buf()
            });
            fs::create_dir_all(saved.parent().unwrap())?;
            fs::copy(path, saved)?;
        }
    }
    for (path, bytes) in edits {
        fs::create_dir_all(path.parent().unwrap())?;
        if path == executable || fs::symlink_metadata(&path).is_ok_and(|m| m.is_symlink()) {
            use std::io::Write;
            use std::os::unix::fs::PermissionsExt;
            let mode = if path == executable { 0o755 } else { 0o644 };
            let mut staged = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
            staged.write_all(&bytes)?;
            staged
                .as_file()
                .set_permissions(fs::Permissions::from_mode(mode))?;
            staged.as_file().sync_all()?;
            staged.persist(&path)?;
        } else {
            fs::write(path, bytes)?;
        }
    }
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(executable, fs::Permissions::from_mode(0o755))?;
    println!(
        "Calendar installed. Backups: {}\nRun hyprctl reload and pkill -SIGUSR2 -x waybar to activate.",
        backup.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gregorian_grids() {
        for year in [1900, 1999, 2000, 2024, 2025, 2026, 2100, 2400] {
            for month in 0..12 {
                let g = grid(year, month);
                let cells = g["cells"].as_array().unwrap();
                assert_eq!(cells.len(), 42);
                assert_eq!(
                    cells.iter().filter(|d| d[1] == month).count(),
                    days(year, month) as usize
                );
                for pair in cells.windows(2) {
                    let (y, m, d) = (
                        pair[0][0].as_i64().unwrap() as i32,
                        pair[0][1].as_i64().unwrap() as i32,
                        pair[0][2].as_i64().unwrap() as i32,
                    );
                    let expected = if d == days(y, m) {
                        let (y, m) = normalize(y, m + 1);
                        json!([y, m, 1])
                    } else {
                        json!([y, m, d + 1])
                    };
                    assert_eq!(pair[1], expected);
                }
            }
        }
        assert_eq!(grid(2026, 11)["cells"][0], json!([2026, 10, 30]));
        assert_eq!(grid(2026, 12)["year"], 2027);
        assert_eq!(grid(2026, -1)["year"], 2025);
        assert_eq!(days(2000, 1), 29);
        assert_eq!(days(2100, 1), 28);
    }
    #[test]
    fn targeted_install_preserves_and_backs_up() {
        let tmp = tempfile::tempdir().unwrap();
        let config = tmp.path().join("config");
        let exe = tmp.path().join("bin/calendar");
        for name in [
            "waybar/modules",
            "waybar/style.css",
            "hypr/user_configs/user_layer_rules.lua",
        ] {
            let target = config.join(name);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::copy(repo().join(".config").join(name), target).unwrap();
        }
        let path = config.join("waybar/modules");
        let mut modules: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        modules["custom/test"] = json!({"exec":"unchanged"});
        fs::write(&path, serde_json::to_vec(&modules).unwrap()).unwrap();
        let original = fs::read(&path).unwrap();
        install_at(&config, &exe).unwrap();
        install_at(&config, &exe).unwrap();
        let current: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(current["custom/test"], modules["custom/test"]);
        assert_eq!(
            fs::read_to_string(config.join("waybar/style.css"))
                .unwrap()
                .matches("BEGIN waybar-calendar palette")
                .count(),
            1
        );
        assert_eq!(
            fs::read_to_string(config.join("hypr/user_configs/user_layer_rules.lua"))
                .unwrap()
                .matches("name = \"waybar-calendar\"")
                .count(),
            1
        );
        let mut backups: Vec<_> = fs::read_dir(config.join("calendar-backups"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        backups.sort();
        assert_eq!(backups.len(), 2);
        assert_eq!(
            fs::read(backups[0].join("waybar/modules")).unwrap(),
            original
        );
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(exe).unwrap().permissions().mode() & 0o777,
            0o755
        );
    }
    #[test]
    fn monitor_geometry() {
        let monitors = json!([{"name":"left","x":-1600,"y":-400,"width":1920,"height":1200,"scale":1.2},{"name":"rotated","x":0,"y":0,"width":1920,"height":1080,"scale":1.5,"transform":1}]);
        let layers = json!({"left":{"levels":{"2":[{"namespace":"waybar","y":-397,"h":35,"w":700}]}},"rotated":{"levels":{"2":[{"namespace":"waybar","y":3,"h":35,"w":700}]}}});
        assert_eq!(
            placement(&monitors, &json!({"x":-800,"y":-390}), &layers).unwrap(),
            ("left".into(), 46)
        );
        assert_eq!(
            placement(&monitors, &json!({"x":600,"y":1200}), &layers).unwrap(),
            ("rotated".into(), 46)
        );
        assert!(placement(&monitors, &json!({"x":800,"y":500}), &layers).is_err());
        assert!(placement(&monitors, &json!({"x":-800,"y":-390}), &json!({})).is_err());
    }
}
