//! Shared Hyprsunset control for the key binding and the notification daemon.
use super::runtime::*;
use crate::common::{Result, fail};
use rustix::{
    event::{PollFd, PollFlags, poll},
    fs::inotify,
};
use serde_json::Value;
use std::{fs, io::ErrorKind, os::unix::net::UnixStream, path::PathBuf};

const UNIT: &str = "hyprsunset.service";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NightLight {
    pub enabled: bool,
    pub kelvin: u32,
}

fn ipc() -> Result<PathBuf> {
    Ok(socket(false)?.with_file_name(".hyprsunset.sock"))
}

fn config_path() -> Result<PathBuf> {
    Ok(state()?.join("night-light-kelvin"))
}

pub(crate) fn supported(monitors: &[Value]) -> bool {
    monitors
        .iter()
        .any(|m| m["hardwareDetails"]["backend"] == "drm")
        && exists("hyprsunset")
        && hypr(&["getoption", "render:ctm_animation"]).is_ok_and(|v| v["int"].is_i64())
}

fn saved_temperature() -> u32 {
    config_path()
        .map(text)
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .filter(|k| valid_temperature(*k))
        .unwrap_or(4500)
}

fn valid_temperature(kelvin: u32) -> bool {
    (2500..=6500).contains(&kelvin) && kelvin.is_multiple_of(100)
}

pub(crate) fn read() -> Result<NightLight> {
    let socket = ipc()?;
    let kelvin = saved_temperature();
    let enabled = match socket_reply(&socket, "identity get") {
        Ok(reply) if reply.trim() == "false" => true,
        Ok(reply) if reply.trim() == "true" => false,
        Err(error)
            if error.downcast_ref::<std::io::Error>().is_some_and(|error| {
                matches!(
                    error.kind(),
                    ErrorKind::NotFound | ErrorKind::ConnectionRefused
                )
            }) =>
        {
            false
        }
        Ok(reply) => return fail(format!("Unexpected Hyprsunset identity state: {reply}")),
        Err(error) => return Err(error),
    };
    let kelvin = if enabled {
        socket_reply(&socket, "temperature")?.trim().parse()?
    } else {
        kelvin
    };
    Ok(NightLight { enabled, kelvin })
}

fn send(socket: &std::path::Path, command: &str) -> Result<()> {
    let reply = socket_reply(socket, command)?;
    if reply.trim() == "ok" {
        return Ok(());
    }
    fail(format!("Hyprsunset rejected {command}: {reply}"))
}

pub(crate) fn set(next: NightLight) -> Result<NightLight> {
    if !valid_temperature(next.kelvin) {
        return fail("Expected a temperature from 2500K to 6500K in 100K steps");
    }
    let _guard = lock("night-light")?;
    set_locked(next, next.enabled)
}

fn set_locked(next: NightLight, save_kelvin: bool) -> Result<NightLight> {
    let socket = ipc()?;
    let owner = socket.with_file_name("arch-hyprsunset");
    let state_file = cache()?.join(".hyprsunset_state");
    let temperature_file = config_path()?;
    let previous = read()?;
    let old_temperature = saved_temperature();
    let mut started = false;
    let mut apply = || -> Result<()> {
        if save_kelvin && next.kelvin != old_temperature {
            save(&temperature_file, format!("{}\n", next.kelvin))?;
        }
        if next.enabled {
            if UnixStream::connect(&socket).is_err() {
                let watch = inotify::init(inotify::CreateFlags::CLOEXEC)?;
                inotify::add_watch(
                    &watch,
                    socket.parent().ok_or("Missing socket directory")?,
                    inotify::WatchFlags::CREATE,
                )?;
                let mut fds = [PollFd::new(&watch, PollFlags::IN)];
                run("systemctl", &["--user", "start", UNIT])?;
                started = true;
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
                while UnixStream::connect(&socket).is_err() {
                    let wait = deadline.saturating_duration_since(std::time::Instant::now());
                    let timeout = rustix::event::Timespec {
                        tv_sec: wait.as_secs() as i64,
                        tv_nsec: wait.subsec_nanos().into(),
                    };
                    if wait.is_zero() || poll(&mut fds, Some(&timeout))? == 0 {
                        return fail("Hyprsunset did not open its control socket");
                    }
                    let mut events = [0_u8; 4096];
                    rustix::io::read(&watch, &mut events)?;
                }
                save(&owner, "")?;
            }
            send(&socket, &format!("temperature {}", next.kelvin))?;
        } else if UnixStream::connect(&socket).is_ok() {
            send(&socket, "identity")?;
        }
        let state = if next.enabled { "on\n" } else { "off\n" };
        if text(&state_file) != state {
            save(&state_file, state)?;
        }
        if !next.enabled && owner.exists() {
            run("systemctl", &["--user", "stop", UNIT])?;
            let _ = fs::remove_file(&owner);
        }
        Ok(())
    };
    if let Err(error) = apply() {
        if started {
            let _ = run("systemctl", &["--user", "stop", UNIT]);
            let _ = fs::remove_file(&owner);
        } else if UnixStream::connect(&socket).is_ok() {
            let command = if previous.enabled {
                format!("temperature {}", previous.kelvin)
            } else {
                "identity".to_owned()
            };
            let _ = send(&socket, &command);
        }
        if saved_temperature() != old_temperature {
            let _ = save(&temperature_file, format!("{old_temperature}\n"));
        }
        let _ = save(&state_file, if previous.enabled { "on\n" } else { "off\n" });
        return Err(error);
    }
    read()
}

pub(crate) fn cli(args: &[String]) -> Result<()> {
    let action = action(args, "toggle", &["on", "off", "toggle", "status", "init"])?;
    let _guard = lock("night-light")?;
    let saved = text(cache()?.join(".hyprsunset_state")).trim() == "on";
    let current = read()?;
    if action == "status" {
        println!(
            "{}",
            serde_json::json!({
                "text": crate::icons::glyph(if current.enabled { "sunset" } else { "sun" }),
                "class": if current.enabled { "on" } else { "off" },
                "tooltip": if current.enabled { "Night light on" } else { "Night light off" },
            })
        );
        return Ok(());
    }
    let enabled = match action {
        "init" if !saved => return Ok(()),
        "init" | "on" => true,
        "off" => false,
        _ => !current.enabled,
    };
    let kelvin = if let Ok(value) = std::env::var("HYPRSUNSET_TEMP") {
        let kelvin = value.parse::<u32>()?;
        if !(1000..=20000).contains(&kelvin) {
            return fail("Invalid color temperature");
        }
        kelvin
    } else {
        saved_temperature()
    };
    set_locked(NightLight { enabled, kelvin }, false)?;
    if action != "init" {
        let _ = run("pkill", &["-RTMIN+9", "waybar"]);
        notify("Night light", if enabled { "Enabled" } else { "Disabled" });
    }
    Ok(())
}
