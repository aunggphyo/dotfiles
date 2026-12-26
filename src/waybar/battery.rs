//! On-demand battery and power mode popup.
use crate::common::{Result, fail, home, repo};
use serde_json::Value;
use std::os::{fd::AsRawFd, unix::process::CommandExt};
use std::{
    env, fs,
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};

fn config() -> Result<PathBuf> {
    Ok(env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or(home()?.join(".config")))
}
pub(crate) fn dismiss_competing_panels(layers: &Value) {
    let competing = layers
        .as_object()
        .into_iter()
        .flat_map(|outputs| outputs.values())
        .filter_map(|output| output["levels"].as_object())
        .flat_map(|levels| levels.values())
        .filter_map(Value::as_array)
        .flatten()
        .any(|layer| {
            matches!(
                layer["namespace"].as_str(),
                Some("nox-quick-settings" | "nox-notification-center")
            )
        });
    if competing {
        crate::notify::client::dismiss_panels();
    }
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
    let [monitors, cursor, layers] = crate::workflows::runtime::popup_geometry()?;
    dismiss_competing_panels(&layers);
    let anchor = super::popup::placement(&monitors, &cursor, &layers)?;
    let left = anchor.left(super::popup::BATTERY_WIDTH);
    let (screen, top, bottom) = (anchor.screen, anchor.distance, anchor.bottom);
    if crate::workflows::runtime::popup_command(
        "batteryMenu",
        serde_json::json!([screen, top, left, bottom]),
    )?
    .is_some()
    {
        return Ok(());
    }
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(PathBuf::from(env::var("XDG_RUNTIME_DIR")?).join("waybar-battery-menu.lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            if crate::workflows::runtime::wait_for_popup(
                "batteryMenu",
                serde_json::json!([screen, top, left, bottom]),
                Duration::from_secs(1),
            )? || Command::new("timeout")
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
                    &bottom.to_string(),
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()?
                .success()
            {
                return Ok(());
            }
            return fail("Battery popup is locked but did not respond to IPC");
        }
        Err(e) => return Err(e.into()),
    }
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
        .env("BATTERY_MENU_BOTTOM", if bottom { "1" } else { "0" })
        .env("QT_QPA_PLATFORM", "wayland")
        .exec()
        .into())
}
