//! Native supervisors and the Cava/Waybar stream bridge.
use super::runtime::*;
use crate::common::Result;
use std::{
    fs,
    process::{Command, Stdio},
    time::Duration,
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
    let watches = || -> Result<super::file_watch::DirectoryWatch> {
        let mut watch = super::file_watch::DirectoryWatch::new()?;
        watch.add(&c, false)?;
        for dir in &roots {
            if dir.is_dir() {
                watch.add(dir, true)?;
            }
        }
        Ok(watch)
    };
    let mut watch = watches()?;
    let mut invalid = std::collections::BTreeSet::new();
    loop {
        watch.wait(None)?;
        let mut changed = std::collections::BTreeSet::new();
        let mut rescan = false;
        loop {
            let mut rebuild = false;
            watch.drain(|path, flags| {
                if path.as_os_str().is_empty() || roots.iter().any(|root| path.starts_with(root)) {
                    rebuild |= path.as_os_str().is_empty()
                        || flags.intersects(
                            rustix::fs::inotify::ReadFlags::ISDIR
                                | rustix::fs::inotify::ReadFlags::MOVE_SELF
                                | rustix::fs::inotify::ReadFlags::DELETE_SELF,
                        );
                    if path.extension().is_some_and(|ext| ext == "lua") {
                        changed.insert(path.to_owned());
                    }
                }
            })?;
            if rebuild {
                rescan = true;
                watch = watches()?;
            }
            if (!rescan && changed.is_empty()) || !watch.wait(Some(Duration::from_millis(150)))? {
                break;
            }
        }
        if !rescan && changed.is_empty() {
            continue;
        }
        if rescan {
            invalid.clear();
            for dir in &roots {
                changed.extend(
                    crate::common::walk(dir)?
                        .into_iter()
                        .filter(|p| p.extension().is_some_and(|e| e == "lua")),
                );
            }
        }
        for path in changed {
            invalid.remove(&path);
            if path.is_file()
                && let Err(error) = run("luac", &["-p", &path.to_string_lossy()])
            {
                eprintln!("arch: {error}");
                notify("Lua configuration error", &path.to_string_lossy());
                invalid.insert(path);
            }
        }
        if invalid.is_empty()
            && let Err(e) = hypr_command(&["reload"])
        {
            eprintln!("arch: {e}");
        }
    }
}

pub fn cava() -> Result<()> {
    let file = tempfile::Builder::new()
        .prefix("arch-cava-")
        .suffix(".conf")
        .tempfile()?;
    save(file.path(),b"[general]\nframerate = 30\nbars = 8\nsleep_timer = 0\nsensitivity = 120\n[input]\nmethod = pulse\nsource = auto\n[output]\nmethod = raw\nraw_target = /dev/stdout\ndata_format = ascii\nascii_max_range = 7\n")?;
    use std::os::unix::process::CommandExt;
    let mut command = Command::new("cava");
    command.arg("-p").arg(file.path()).stdout(Stdio::piped());
    let parent = rustix::process::getpid();
    // SAFETY: only Linux system calls run between fork and exec.
    unsafe {
        command.pre_exec(move || {
            rustix::process::set_parent_process_death_signal(Some(rustix::process::Signal::TERM))?;
            if rustix::process::getppid() != Some(parent) {
                return Err(std::io::ErrorKind::Interrupted.into());
            }
            Ok(())
        });
    }
    let mut cava = ChildGuard(Some(command.spawn()?));
    let stream = cava
        .0
        .as_mut()
        .unwrap()
        .stdout
        .take()
        .ok_or("No Cava output")?;
    crate::waybar::audio::render(std::io::BufReader::new(stream))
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
