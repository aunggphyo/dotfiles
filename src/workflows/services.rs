//! Native supervisors and the Cava/Waybar stream bridge.
use super::runtime::*;
use crate::common::{Result, fail};
use std::{
    fs,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub fn clipboard_watcher() -> Result<()> {
    fs::create_dir_all(runtime()?)?;
    let file = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(runtime()?.join("arch-clipboard-watcher.lock"))?;
    if file.try_lock().is_err() {
        return Ok(());
    }
    let display = std::env::var("WAYLAND_DISPLAY").ok();
    let root = runtime()?;
    let mut resolved = None;
    for _ in 0..200 {
        if let Some(ref display) = display
            && root.join(display).exists()
        {
            resolved = Some(display.clone());
            break;
        }
        if let Ok(entries) = fs::read_dir(&root)
            && let Some(path) = entries.filter_map(|e| e.ok()).map(|e| e.path()).find(|p| {
                p.file_name().is_some_and(|s| {
                    s.to_string_lossy().starts_with("wayland-")
                        && !s.to_string_lossy().contains("awww")
                }) && !p.extension().is_some_and(|s| s == "lock")
            })
        {
            resolved = path.file_name().map(|s| s.to_string_lossy().into_owned());
            break;
        }
        sleep(100)
    }
    handle_signals();
    let display = resolved.ok_or("No Wayland display socket")?;
    while running() && root.join(&display).exists() {
        let mut child = ChildGuard(Some(
            Command::new("wl-paste")
                .args(["--watch", "cliphist", "store"])
                .env("WAYLAND_DISPLAY", &display)
                .spawn()?,
        ));
        while running() && child.0.as_mut().unwrap().try_wait()?.is_none() {
            sleep(100)
        }
        if running() {
            sleep(1000)
        }
    }

    Ok(())
}

pub fn lua_watch() -> Result<()> {
    fs::create_dir_all(runtime()?)?;
    let file = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(runtime()?.join("arch-lua-watcher.lock"))?;
    if file.try_lock().is_err() {
        return Ok(());
    }
    let c = config()?.join("hypr");
    let roots = [c.join("lua"), c.join("configs"), c.join("user_configs")];
    let mut previous = std::collections::BTreeMap::new();
    let read = || -> Result<std::collections::BTreeMap<std::path::PathBuf, SystemTimeKey>> {
        let mut result = std::collections::BTreeMap::new();
        for root in &roots {
            for path in crate::common::walk(root)? {
                if path.extension().is_some_and(|s| s == "lua") {
                    let meta = fs::metadata(&path)?;
                    result.insert(
                        path,
                        SystemTimeKey(
                            meta.len(),
                            meta.modified()?
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_nanos(),
                        ),
                    );
                }
            }
        }
        Ok(result)
    };
    previous.extend(read()?);
    let mut last_reload = Instant::now();
    handle_signals();
    while running() {
        sleep(500);
        let current = read()?;
        if current == previous {
            continue;
        }
        let changed = current
            .iter()
            .filter(|(path, key)| previous.get(*path) != Some(*key))
            .map(|(path, _)| path.clone())
            .collect::<Vec<_>>();
        previous = current;
        let mut valid = true;
        for path in changed {
            if let Err(e) = run("luac", &["-p", &path.to_string_lossy()]) {
                valid = false;
                eprintln!("arch: {e}");
                notify("Lua configuration error", &path.to_string_lossy());
            }
        }
        if valid && last_reload.elapsed() > Duration::from_millis(500) {
            if let Err(e) = run("hyprctl", &["reload"]) {
                eprintln!("arch: {e}")
            }
            last_reload = Instant::now();
        }
    }
    Ok(())
}
#[derive(PartialEq, Eq)]
struct SystemTimeKey(u64, u128);

pub fn cava() -> Result<()> {
    let file = tempfile::Builder::new()
        .prefix("arch-cava-")
        .suffix(".conf")
        .tempfile()?;
    let colors = config()?.join("hypr/wallust/templates/colors-cava");
    let _ = colors;
    save(file.path(),b"[general]\nframerate = 30\nbars = 8\nsleep_timer = 0\nsensitivity = 120\n[input]\nmethod = pulse\nsource = auto\n[output]\nmethod = raw\nraw_target = /dev/stdout\ndata_format = ascii\nascii_max_range = 7\n")?;
    handle_signals();
    let mut cava = ChildGuard(Some(
        Command::new("cava")
            .arg("-p")
            .arg(file.path())
            .stdout(Stdio::piped())
            .spawn()?,
    ));
    let stream = cava
        .0
        .as_mut()
        .unwrap()
        .stdout
        .take()
        .ok_or("No Cava output")?;
    let mut renderer = ChildGuard(Some(
        Command::new(std::env::current_exe()?)
            .arg("audio-visualizer")
            .stdin(Stdio::from(stream))
            .spawn()?,
    ));
    let mut result = None;
    while running() {
        if let Some(status) = renderer.0.as_mut().unwrap().try_wait()? {
            result = Some(status);
            break;
        }
        sleep(100);
    }
    if result.is_some_and(|s| !s.success()) {
        return fail("Audio visualization failed");
    }
    Ok(())
}
pub fn lid(args: &[String]) -> Result<()> {
    let a = action(args, "refresh", &["refresh"])?;
    let _ = a;
    let _lock = lock("lid-refresh")?;
    super::wallpaper::daemon()?;
    super::session::waybar(&["restart".into()])
}
pub fn monitor_watch(args: &[String]) -> Result<()> {
    super::displays::watcher(args)
}
pub fn kill_active() -> Result<()> {
    let window = hypr(&["activewindow"])?;
    let pid = window["pid"]
        .as_u64()
        .filter(|p| *p > 1)
        .ok_or("No active window PID")?;
    run("kill", &["-TERM", &pid.to_string()])
}
