//! On-demand battery and power mode popup.
use crate::common::{Result, fail, home, repo};
use serde_json::Value;
use std::os::{fd::AsRawFd, unix::process::CommandExt};
use std::{
    env, fs,
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

fn config() -> Result<PathBuf> {
    Ok(env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or(home()?.join(".config")))
}
fn number(v: &Value, key: &str) -> Result<f64> {
    v[key]
        .as_f64()
        .ok_or_else(|| format!("Missing numeric {key}").into())
}
pub(crate) fn placement(
    monitors: &Value,
    cursor: &Value,
    layers: &Value,
) -> Result<(String, i64, i64)> {
    placement_with_size(monitors, cursor, layers, 290.0, 8.0)
}

pub(crate) fn placement_with_size(
    monitors: &Value,
    cursor: &Value,
    layers: &Value,
    popup_w: f64,
    gap: f64,
) -> Result<(String, i64, i64)> {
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
        let monitor_w = w / scale;
        let left = ((cx - x) - popup_w / 2.0).clamp(8.0, (monitor_w - popup_w - 8.0).max(8.0));
        return Ok((
            name.into(),
            (number(bar, "y")? - y + number(bar, "h")? + gap).round() as i64,
            left.round() as i64,
        ));
    }
    fail("No monitor under the pointer")
}
pub fn main(args: &[String]) -> Result<()> {
    if matches!(args, [flag] if flag == "--help" || flag == "-h") {
        println!("Usage: arch battery-menu");
        return Ok(());
    }
    if !args.is_empty() {
        return fail("Usage: arch battery-menu");
    }
    let exe = env::current_exe()?;
    let shell = if exe.starts_with(repo().join("target")) {
        repo().join(".config/quickshell/battery_menu")
    } else {
        config()?.join("quickshell/battery_menu")
    };
    if !shell.join("shell.qml").is_file() {
        return fail("Battery menu QML is missing; run arch install --config");
    }
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(PathBuf::from(env::var("XDG_RUNTIME_DIR")?).join("waybar-battery-menu.lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            let [monitors, cursor, layers] = crate::workflows::runtime::popup_geometry()?;
            let (screen, top, left) = placement(&monitors, &cursor, &layers)?;
            for _ in 0..20 {
                if Command::new("timeout")
                    .args(["2", "quickshell", "-p"])
                    .arg(&shell)
                    .args([
                        "ipc",
                        "call",
                        "batteryMenu",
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
    let (screen, top, left) = placement(&monitors, &cursor, &layers)?;
    unsafe extern "C" {
        fn fcntl(fd: i32, cmd: i32, ...) -> i32;
    }
    if unsafe { fcntl(lock.as_raw_fd(), 2, 0) } == -1 {
        return Err(std::io::Error::last_os_error().into());
    }
    Err(Command::new("quickshell")
        .args(["-n", "-p"])
        .arg(shell)
        .env("BATTERY_MENU_EXECUTABLE", exe)
        .env("BATTERY_MENU_SCREEN", screen)
        .env("BATTERY_MENU_TOP", top.to_string())
        .env("BATTERY_MENU_LEFT", left.to_string())
        .env("QT_QPA_PLATFORM", "wayland")
        .exec()
        .into())
}

#[cfg(test)]
mod placement_tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn quick_settings_placement_respects_monitor_origin_rotation_scale_and_gap() {
        let monitors = json!([
            {"name":"left", "x":-1920, "y":100, "width":1920, "height":1080, "scale":1.0},
            {"name":"rotated", "x":0, "y":-200, "width":1200, "height":1920, "scale":1.5, "transform":1}
        ]);
        let layers = json!({
            "left":{"levels":{"2":[{"namespace":"waybar", "x":-1914, "y":103,"w":1908,"h":35}]}},
            "rotated":{"levels":{"2":[{"namespace":"waybar", "x":6, "y":-197,"w":1268,"h":35}]}}
        });
        assert_eq!(
            placement_with_size(&monitors, &json!({"x":-1900,"y":110}), &layers, 350., 6.).unwrap(),
            ("left".into(), 44, 8)
        );
        assert_eq!(
            placement_with_size(&monitors, &json!({"x":1270,"y":-180}), &layers, 350., 6.).unwrap(),
            ("rotated".into(), 44, 922)
        );
        assert!(
            placement_with_size(&monitors, &json!({"x":2000,"y":2000}), &layers, 350., 6.).is_err()
        );
    }
}
