//! Short-lived launcher shared by the compositor's system and user startup lists.
use crate::common::{Result, fail, home};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    os::unix::fs::FileTypeExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn session(root: &Path) -> Result<(String, PathBuf)> {
    let hypr = root.join("hypr");
    if let Ok(sig) = env::var("HYPRLAND_INSTANCE_SIGNATURE") {
        if Path::new(&sig).file_name().and_then(|s| s.to_str()) != Some(sig.as_str()) {
            return fail("Invalid compositor instance");
        }
        return Ok((sig.clone(), hypr.join(sig)));
    }
    let mut dirs = fs::read_dir(hypr)?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().join(".socket.sock").exists());
    let entry = dirs.next().ok_or("No active Hyprland instance")?;
    if dirs.next().is_some() {
        return fail("Ambiguous Hyprland instance");
    }
    Ok((
        entry
            .file_name()
            .into_string()
            .map_err(|_| "Invalid instance name")?,
        entry.path(),
    ))
}

fn ready_display(root: &Path, instance: &Path) -> Result<String> {
    let cache = instance.join("arch-startup-display");
    let socket_exists = |name: &str| {
        !name.is_empty() && fs::metadata(root.join(name)).is_ok_and(|m| m.file_type().is_socket())
    };
    if let Ok(name) = fs::read_to_string(&cache)
        && socket_exists(&name)
    {
        return Ok(name);
    }
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let display = env::var("WAYLAND_DISPLAY")
            .ok()
            .filter(|name| socket_exists(name))
            .or_else(|| {
                let mut names = fs::read_dir(root)
                    .ok()?
                    .filter_map(|e| e.ok()?.file_name().into_string().ok())
                    .filter(|name| {
                        name.strip_prefix("wayland-")
                            .is_some_and(|n| n.parse::<u32>().is_ok())
                            && socket_exists(name)
                    });
                let name = names.next()?;
                names.next().is_none().then_some(name)
            });
        if let Some(name) = display
            && let Ok(reply) =
                super::runtime::socket_reply(&instance.join(".socket.sock"), "j/monitors")
            && serde_json::from_str::<Vec<serde_json::Value>>(&reply).is_ok_and(|m| !m.is_empty())
        {
            fs::write(&cache, &name)?;
            return Ok(name);
        }
        if Instant::now() >= deadline {
            return fail("Hyprland startup timed out waiting for an output");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

pub fn start(args: &[String]) -> Result<()> {
    let (group, mut rest) = args.split_first().ok_or("Missing startup list")?;
    if !matches!(group.as_str(), "system" | "user") {
        return fail("Unknown startup list");
    }
    let root = env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(format!("/run/user/{}", rustix::process::getuid().as_raw()))
        });
    let (sig, instance) = session(&root)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(instance.join("arch-startup.lock"))?;
    lock.lock()?;
    let display = ready_display(&root, &instance)?;
    let home = home()?;
    let mut errors = Vec::new();
    while let Some((count, args)) = rest.split_first() {
        let n: usize = count.parse()?;
        let (argv, tail) = args
            .split_at_checked(n.max(1))
            .ok_or("Incomplete startup entry")?;
        rest = tail;
        let digest: String = Sha256::digest(serde_json::to_vec(&(n, argv))?)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let id = format!("{group}-{digest}");
        let marker = instance.join(format!("{id}.started"));
        if marker.exists() {
            continue;
        }
        let mut command = if n == 0 {
            let mut cmd = Command::new("sh");
            cmd.args(["-c", &argv[0]]);
            cmd
        } else {
            let expand = |s: &String| {
                s.strip_prefix("$HOME/")
                    .map_or_else(|| PathBuf::from(s), |rest| home.join(rest))
            };
            let mut cmd = Command::new(expand(&argv[0]));
            cmd.args(argv[1..].iter().map(expand));
            cmd
        };
        let log = fs::File::create(instance.join(format!("{id}.log")))?;
        command
            .env("XDG_RUNTIME_DIR", &root)
            .env("WAYLAND_DISPLAY", &display)
            .env("HYPRLAND_INSTANCE_SIGNATURE", &sig)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log);
        match command.spawn() {
            Ok(_) => fs::write(marker, argv.join(" "))?,
            Err(error) => errors.push(format!("{}: {error}", argv[0])),
        }
    }
    if !errors.is_empty() {
        return fail(errors.join("\n"));
    }
    Ok(())
}
