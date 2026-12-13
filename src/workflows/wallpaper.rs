//! Per-monitor wallpaper state, effects and color generation.
use super::runtime::*;
use crate::common::{Result, fail};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    env, fs,
    io::{BufRead, BufReader, Write},
    os::unix::{
        fs::symlink,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};
pub fn backend() -> &'static str {
    if exists("awww") { "awww" } else { "swww" }
}
pub fn scan(root: &Path, extensions: &[&str]) -> Result<Vec<PathBuf>> {
    let mut dirs = vec![root.to_owned()];
    let mut seen = HashSet::new();
    let mut files = vec![];
    while let Some(dir) = dirs.pop() {
        let Ok(real) = dir.canonicalize() else {
            continue;
        };
        if !seen.insert(real) {
            continue;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries {
            let p = entry?.path();
            if p.is_dir() {
                dirs.push(p)
            } else if p.is_file()
                && p.extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| extensions.iter().any(|e| s.eq_ignore_ascii_case(e)))
            {
                files.push(p)
            }
        }
    }
    files.sort();
    Ok(files)
}
pub fn directory() -> Result<PathBuf> {
    Ok(output("xdg-user-dir", &["PICTURES"])
        .ok()
        .map(PathBuf::from)
        .unwrap_or(crate::common::home()?.join("Pictures"))
        .join("wallpapers"))
}
pub fn focused() -> Result<String> {
    let monitors = hypr(&["monitors"])?;
    array(&monitors)
        .iter()
        .find(|m| m["focused"] == true)
        .map(|m| strv(m, "name").into())
        .ok_or_else(|| "No focused monitor".into())
}
fn link(source: &Path, dest: &Path) -> Result<()> {
    fs::create_dir_all(dest.parent().ok_or("Invalid wallpaper link")?)?;
    let temp = tempfile::NamedTempFile::new_in(dest.parent().unwrap())?;
    let path = temp.path().to_owned();
    temp.close()?;
    symlink(source, &path)?;
    if let Err(e) = fs::rename(&path, dest) {
        let _ = fs::remove_file(path);
        return Err(e.into());
    }
    Ok(())
}
fn copy(source: &Path, dest: &Path) -> Result<()> {
    if source.canonicalize().ok() == dest.canonicalize().ok() && dest.exists() {
        return Ok(());
    }
    save(dest, fs::read(source)?)
}
pub fn current(monitor: &str) -> Result<PathBuf> {
    let c = config()?;
    let candidates = [
        c.join(format!("hypr/rofi/.current_wallpaper_{monitor}")),
        c.join(format!(
            "hypr/wallpaper_effects/.wallpaper_current_{monitor}"
        )),
        c.join("hypr/rofi/.current_wallpaper"),
        c.join("hypr/wallpaper_effects/.wallpaper_current"),
    ];
    if let Ok(query) = output(backend(), &["query"]) {
        for line in query.lines() {
            if line
                .trim_start()
                .trim_start_matches("Monitor ")
                .starts_with(&format!("{monitor}:"))
                && let Some((_, path)) = line.split_once("image:")
            {
                let path = PathBuf::from(path.trim());
                if path.is_file() {
                    return Ok(path);
                }
            }
        }
    }
    for path in candidates {
        if path.is_file() {
            return Ok(path.canonicalize()?);
        }
    }
    for base in [cache()?.join("awww"), cache()?.join("swww")] {
        let raw = fs::read(base.join(monitor)).unwrap_or_default();
        let raw = String::from_utf8_lossy(&raw).replace('\0', "");
        for line in raw.lines().filter(|s| !s.starts_with("filter")) {
            let p = PathBuf::from(line.trim());
            if p.is_file() {
                return Ok(p);
            }
            if let Some(i) = line.find('/') {
                let p = PathBuf::from(&line[i..]);
                if p.is_file() {
                    return Ok(p);
                }
            }
        }
    }
    scan(
        &directory()?,
        &["jpg", "jpeg", "png", "gif", "bmp", "tiff", "webp"],
    )?
    .first()
    .cloned()
    .ok_or_else(|| "No wallpaper is available".into())
}
pub fn focused_link() -> Result<()> {
    let path = current(&focused()?)?;
    link(
        &path,
        &config()?.join("hypr/rofi/.current_wallpaper_focused"),
    )
}
fn ensure() -> Result<()> {
    let _lock = lock("wallpaper-daemon")?;
    let backend = backend();
    if status(backend, &["query"]) {
        return Ok(());
    }
    if backend == "awww" {
        launch("awww-daemon", &[])?
    } else {
        launch("swww-daemon", &["--format", "xrgb"])?
    }
    for _ in 0..50 {
        if status(backend, &["query"]) {
            return Ok(());
        }
        sleep(100)
    }
    fail("Wallpaper daemon did not become ready")
}
fn resize(_path: &Path, _monitor: &str) -> Result<&'static str> {
    Ok(
        if env::var("WALLPAPER_RESIZE_MODE").as_deref() == Ok("fit") {
            "fit"
        } else {
            "crop"
        },
    )
}

fn persist(path: &Path, monitor: &str, base: bool) -> Result<()> {
    let c = config()?;
    for suffix in [String::new(), format!("_{monitor}")] {
        link(
            path,
            &c.join(format!("hypr/rofi/.current_wallpaper{suffix}")),
        )?;
        copy(
            path,
            &c.join(format!("hypr/wallpaper_effects/.wallpaper_current{suffix}")),
        )?;
        if base {
            copy(
                path,
                &c.join(format!("hypr/wallpaper_effects/.wallpaper_base{suffix}")),
            )?
        }
    }
    Ok(())
}
pub fn apply(path: &Path, monitor: &str, base: bool) -> Result<()> {
    let _guard = lock(&format!("wallpaper-{monitor}"))?;
    apply_wallpaper(path, monitor, base, None)
}

fn effect_state(monitor: &str) -> Result<PathBuf> {
    Ok(config()?.join(format!(
        "hypr/wallpaper_effects/.wallpaper_effect_{monitor}"
    )))
}

fn record_effect(monitor: &str, effect: Option<&str>) -> Result<()> {
    let state = effect_state(monitor)?;
    if let Some(name) = effect {
        save(state, name)?;
    } else {
        match fs::remove_file(state) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn apply_wallpaper(path: &Path, monitor: &str, base: bool, effect: Option<&str>) -> Result<()> {
    if !path.is_file() {
        return fail("Wallpaper does not exist");
    }
    let p = path.canonicalize()?;
    let path = p.to_str().ok_or("Non-UTF8 wallpaper path")?;
    // Match the monitor argument through /proc argv rather than a user-supplied regex.
    if let Ok(pids) = output("pgrep", &["-x", "mpvpaper"]) {
        for pid in pids.split_whitespace() {
            let args = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
            if args.split(|b| *b == 0).nth(1) == Some(monitor.as_bytes()) {
                let _ = run("kill", &["-TERM", pid]);
            }
        }
    }
    if p.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| ["mp4", "mkv", "mov", "webm"].contains(&s.to_lowercase().as_str()))
    {
        launch(
            "mpvpaper",
            &[monitor, "-o", "load-scripts=no no-audio --loop", path],
        )?;
        return record_effect(monitor, None);
    }
    ensure()?;
    run(
        backend(),
        &[
            "img",
            "-o",
            monitor,
            "--resize",
            resize(&p, monitor)?,
            path,
            "--transition-type",
            "wipe",
            "--transition-duration",
            "1",
            "--transition-fps",
            "30",
        ],
    )?;
    persist(&p, monitor, base)?;
    record_effect(monitor, effect)?;
    colors(Some(&p))?;
    focused_link()?;
    Ok(())
}
pub fn daemon() -> Result<()> {
    ensure()?;
    let mut monitors = hypr(&["monitors"])?;
    for _ in 0..120 {
        if !array(&monitors).is_empty() {
            break;
        }
        sleep(100);
        monitors = hypr(&["monitors"])?
    }
    for monitor in array(&monitors) {
        let name = strv(monitor, "name");
        if let Ok(path) = current(name) {
            run(
                backend(),
                &[
                    "img",
                    "-o",
                    name,
                    "--resize",
                    resize(&path, name)?,
                    &path.to_string_lossy(),
                ],
            )?
        }
    }
    if let Ok(path) = current(&focused()?) {
        colors(Some(&path))?
    }
    let _ = focused_link();
    Ok(())
}
fn wallpaper_files(monitor: &str) -> Result<Vec<PathBuf>> {
    let mut files = scan(
        &directory()?,
        &[
            "jpg", "jpeg", "png", "gif", "bmp", "tiff", "webp", "mp4", "mkv", "mov", "webm",
        ],
    )?;
    if let Ok(path) = current(monitor)
        && !files.contains(&path)
    {
        files.insert(0, path);
    }
    if files.is_empty() {
        return fail("No wallpaper files found");
    }
    Ok(files)
}

pub fn choose(random: bool, lockscreen: bool) -> Result<()> {
    let mut monitor = None;
    let mut load = || {
        let name = focused()?;
        let files = wallpaper_files(&name)?;
        monitor = Some(name);
        Ok(files)
    };
    let path = if random {
        let files = load()?;
        let index =
            SystemTime::now().duration_since(UNIX_EPOCH)?.subsec_nanos() as usize % files.len();
        files.into_iter().nth(index)
    } else {
        pick(
            if lockscreen {
                "Lock screen wallpaper"
            } else {
                "Wallpaper"
            },
            load,
        )?
    };
    let Some(path) = path else {
        return Ok(());
    };
    if lockscreen {
        set_lock(&path)
    } else {
        apply(&path, monitor.as_deref().ok_or("No focused monitor")?, true)
    }
}

fn pick(title: &str, load: impl FnOnce() -> Result<Vec<PathBuf>>) -> Result<Option<PathBuf>> {
    let shell = config()?.join("quickshell/wallpaper_picker/shell.qml");
    if !shell.is_file() || !exists("qs") {
        let files = load()?;
        let rows = files
            .iter()
            .map(|path| {
                format!(
                    "{}\0icon\x1f{}",
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .replace(['\n', '\r', '\x1f'], " "),
                    match thumbnail_path(path).ok().flatten() {
                        Some((dest, _)) if preview_is_current(path, &dest) => dest,
                        Some(_) => PathBuf::from("video-x-generic"),
                        None => path.clone(),
                    }
                    .display()
                )
            })
            .collect::<Vec<_>>();
        return Ok(menu(title, &rows, "config-wallpaper.rasi")?
            .and_then(|index| files.into_iter().nth(index)));
    }

    let startup = lock("wallpaper-picker")?;
    let session = tempfile::tempdir_in(runtime()?)?;
    let socket_path = session.path().join("wallpaper");
    let listener = UnixListener::bind(&socket_path)?;
    listener.set_nonblocking(true)?;

    let mut child = match popup_command("wallpaper", serde_json::json!([title, socket_path]))? {
        Some(false) => return Ok(None),
        Some(true) => None,
        None => Some(
            Command::new("qs")
                .args(["-n", "-p"])
                .arg(shell)
                .env("ARCH_WALLPAPER_SOCKET", &socket_path)
                .env("ARCH_WALLPAPER_TITLE", title)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .spawn()?,
        ),
    };
    let socket = super::spotlight::connect(listener, child.as_mut());
    if let Some(mut child) = child {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
    drop(startup);
    let Some(mut socket) = socket? else {
        return Ok(None);
    };

    let files = match load() {
        Ok(files) => files,
        Err(error) => {
            if !write_message(
                &mut socket,
                &serde_json::json!({"error": error.to_string()}),
            )? {
                return Ok(None);
            }
            // Leave the loading card available to show the error until dismissed.
            std::io::copy(&mut socket, &mut std::io::sink())?;
            return Err(error);
        }
    };
    let items = files
        .iter()
        .map(|path| {
            let preview = match thumbnail_path(path).ok().flatten() {
                Some((dest, _)) if preview_is_current(path, &dest) => Some(dest),
                Some(_) => None,
                None => Some(path.clone()),
            };
            serde_json::json!({
                "key": path.to_str().map(str::to_owned).unwrap_or_else(|| {
                    format!("invalid-utf8:{}", path_hash(path))
                }),
                "name": path.file_name().unwrap_or_default().to_string_lossy(),
                "thumbnail": preview.as_deref().map(Path::to_string_lossy).unwrap_or_default(),
            })
        })
        .collect::<Vec<_>>();
    if !write_message(&mut socket, &serde_json::json!({"items": items}))? {
        return Ok(None);
    }

    #[derive(serde::Deserialize)]
    struct Request {
        index: usize,
        preview: bool,
    }

    // Decode only previews requested by instantiated tiles. Selection and
    // cancellation remain available while slow image tools are running.
    let mut preview_socket = socket.try_clone()?;
    let (requests, queued) = std::sync::mpsc::channel::<(usize, PathBuf)>();
    std::thread::spawn(move || {
        for (index, path) in queued {
            let preview = thumbnail(&path).ok();
            let message = serde_json::json!({
                "index": index,
                "thumbnail": preview.as_deref().map(Path::to_string_lossy).unwrap_or_default(),
            });
            if !matches!(write_message(&mut preview_socket, &message), Ok(true)) {
                break;
            }
        }
    });
    let mut requested = HashSet::new();
    for line in BufReader::new(socket).lines() {
        let request: Request = serde_json::from_str(&line?)?;
        let Some(path) = files.get(request.index) else {
            return fail("Invalid wallpaper selection");
        };
        if !request.preview {
            return Ok(Some(path.clone()));
        }
        if requested.insert(request.index) {
            let _ = requests.send((request.index, path.clone()));
        }
    }
    Ok(None)
}

fn write_message(socket: &mut UnixStream, message: &serde_json::Value) -> Result<bool> {
    let mut data = serde_json::to_vec(message)?;
    data.push(b'\n');
    match socket.write_all(&data) {
        Ok(()) => Ok(true),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset
            ) =>
        {
            Ok(false)
        }
        Err(error) => Err(error.into()),
    }
}

fn thumbnail_path(path: &Path) -> Result<Option<(PathBuf, String)>> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    if !["gif", "mp4", "mkv", "mov", "webm"].contains(&ext.as_str()) {
        return Ok(None);
    }
    let hash = path_hash(path);
    let dest = cache()?
        .join("wallpaper-picker")
        .join(format!("{hash}.png"));
    Ok(Some((dest, ext)))
}

fn path_hash(path: &Path) -> String {
    Sha256::digest(path.as_os_str().as_encoded_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn preview_is_current(source: &Path, dest: &Path) -> bool {
    let modified = |path: &Path| fs::metadata(path).and_then(|info| info.modified());
    match (modified(source), modified(dest)) {
        (Ok(source), Ok(dest)) => source <= dest,
        _ => false,
    }
}

fn thumbnail(path: &Path) -> Result<PathBuf> {
    let Some((dest, ext)) = thumbnail_path(path)? else {
        return Ok(path.to_owned());
    };
    if !preview_is_current(path, &dest) {
        let parent = dest.parent().unwrap();
        fs::create_dir_all(parent)?;
        let preview = tempfile::Builder::new()
            .suffix(".png")
            .tempfile_in(parent)?;
        let preview_path = preview.path().to_string_lossy();
        if ext == "gif" {
            run(
                "magick",
                &[
                    &format!("{}[0]", path.display()),
                    "-resize",
                    "160x100",
                    &preview_path,
                ],
            )?
        } else {
            run(
                "ffmpeg",
                &[
                    "-nostdin",
                    "-v",
                    "error",
                    "-y",
                    "-i",
                    &path.to_string_lossy(),
                    "-vf",
                    "scale=160:100:force_original_aspect_ratio=decrease",
                    "-frames:v",
                    "1",
                    &preview_path,
                ],
            )?
        }
        preview.persist(&dest)?;
    }
    Ok(dest)
}
pub fn set_lock(path: &Path) -> Result<()> {
    let c = config()?;
    let final_path =
        if path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
            ["mp4", "mkv", "mov", "webm", "gif"].contains(&s.to_lowercase().as_str())
        }) {
            let dest = cache()?.join("arch/lock-wallpaper.png");
            fs::create_dir_all(dest.parent().unwrap())?;
            run(
                "ffmpeg",
                &[
                    "-nostdin",
                    "-v",
                    "error",
                    "-y",
                    "-i",
                    &path.to_string_lossy(),
                    "-frames:v",
                    "1",
                    &dest.to_string_lossy(),
                ],
            )?;
            dest
        } else {
            path.canonicalize()?
        };
    let dest = c.join("hypr/wallpaper_effects/.wallpaper_lock");
    copy(&final_path, &dest)?;
    for name in ["hyprlock.conf", "hyprlock-2k.conf", "hyprlock-1080p.conf"] {
        let conf = c.join("hypr").join(name);
        if !conf.is_file() {
            continue;
        }
        let mut in_background = false;
        let mut inserted = false;
        let mut lines = vec![];
        for line in text(&conf).lines() {
            if line.trim_start().starts_with("background") && line.contains('{') {
                in_background = true;
                inserted = false;
                lines.push(line.to_owned());
                lines.push(format!("    path = {}", dest.display()));
                continue;
            }
            if in_background && line.trim_start().starts_with("path") && line.contains('=') {
                continue;
            }
            if in_background && line.trim() == "}" {
                in_background = false;
                inserted = true
            }
            lines.push(line.to_owned())
        }
        if !inserted {
            lines.push(format!("background {{\n    path = {}\n}}", dest.display()))
        }
        save(conf, lines.join("\n") + "\n")?
    }
    let _ = run("pkill", &["-USR1", "-x", "hyprlock"]);
    notify("Lock screen", "Wallpaper updated");
    Ok(())
}
pub fn effects() -> Result<()> {
    use super::spotlight::{self, Row};

    let effects: [(&str, &[&str]); 18] = [
        ("No Effects", &[]),
        (
            "Black & White",
            &["-colorspace", "gray", "-sigmoidal-contrast", "10,40%"],
        ),
        ("Blurred", &["-blur", "0x10"]),
        ("Charcoal", &["-charcoal", "0x5"]),
        ("Edge Detect", &["-edge", "1"]),
        ("Emboss", &["-emboss", "0x5"]),
        ("Frame Raised", &["+raise", "150"]),
        ("Frame Sunk", &["-raise", "150"]),
        ("Negate", &["-negate"]),
        ("Oil Paint", &["-paint", "4"]),
        ("Posterize", &["-posterize", "4"]),
        ("Polaroid", &["-polaroid", "0"]),
        ("Sepia Tone", &["-sepia-tone", "65%"]),
        ("Solarize", &["-solarize", "80%"]),
        ("Sharpen", &["-sharpen", "0x5"]),
        ("Vignette", &["-vignette", "0x3"]),
        (
            "Vignette-black",
            &["-background", "black", "-vignette", "0x3"],
        ),
        ("Zoomed", &["-gravity", "Center", "-extent", "1:1"]),
    ];
    let presentation = [
        ("image", "Original wallpaper"),
        ("circle-dot", "High-contrast grayscale"),
        ("droplets", "Soft focus"),
        ("file-input", "Charcoal drawing"),
        ("scan-line", "Outline edges"),
        ("layers", "Raised relief"),
        ("external-link", "Raised border"),
        ("minimize", "Inset border"),
        ("circle-half", "Invert colors"),
        ("paintbrush", "Painted texture"),
        ("layers", "Reduce tonal levels"),
        ("camera", "Instant-photo frame"),
        ("sunset", "Warm brown tones"),
        ("sun-dim", "Invert bright tones"),
        ("scan-line", "Enhance detail"),
        ("focus", "Softened edges"),
        ("focus", "Blackened edges"),
        ("search", "Square center crop"),
    ];
    let mut target = None;
    let Some(selection) = spotlight::pick("effects", || {
        let monitor = focused()?;
        let config = config()?;
        let modified = config.join(format!(
            "hypr/wallpaper_effects/.wallpaper_modified_{monitor}.png"
        ));
        let applied =
            fs::canonicalize(config.join(format!("hypr/rofi/.current_wallpaper_{monitor}"))).ok();
        let active = if applied.is_some() && applied == fs::canonicalize(&modified).ok() {
            text(effect_state(&monitor)?)
        } else {
            effects[0].0.into()
        };
        target = Some((monitor, config, modified));
        Ok(effects
            .iter()
            .zip(presentation)
            .enumerate()
            .map(|(index, ((name, _), (icon, detail)))| Row {
                label: (*name).into(),
                detail: detail.into(),
                icon,
                active: *name == active.trim(),
                value: index.to_string(),
                ..Row::default()
            })
            .collect())
    })?
    else {
        return Ok(());
    };
    let (monitor, config, dest) = target.ok_or("Missing wallpaper effect target")?;
    let _guard = lock(&format!("wallpaper-{monitor}"))?;
    let index = selection.value.parse::<usize>()?;
    let base = config.join(format!("hypr/wallpaper_effects/.wallpaper_base_{monitor}"));
    let source = if base.is_file() {
        base
    } else {
        current(&monitor)?
    };
    if index == 0 {
        return apply_wallpaper(&source, &monitor, false, Some(effects[0].0));
    }
    let src = source.to_string_lossy();
    let dst = dest.to_string_lossy();
    let mut args = vec![src.as_ref()];
    args.extend(effects[index].1);
    args.push(dst.as_ref());
    run("magick", &args)?;
    apply_wallpaper(&dest, &monitor, false, Some(effects[index].0))
}
pub fn wallust_args() -> Result<Vec<String>> {
    let dir = config()?.join("hypr/wallust");
    let version = output("wallust", &["--version"]).unwrap_or_default();
    let v4 = version
        .split_whitespace()
        .nth(1)
        .is_some_and(|v| v.starts_with('4'));
    let names = if v4 {
        ["wallust-v4.toml", "wallust.toml"]
    } else {
        ["wallust.toml", "wallust-v4.toml"]
    };
    for name in names {
        let path = dir.join(name);
        if path.is_file() {
            return Ok(vec![
                "--templates-dir".into(),
                dir.join("templates").to_string_lossy().into(),
                "-C".into(),
                path.to_string_lossy().into(),
            ]);
        }
    }
    Ok(vec![])
}
pub fn colors(path: Option<&Path>) -> Result<()> {
    let owned;
    if let Some(path) = path {
        owned = path.to_owned()
    } else {
        owned = current(&focused()?)?
    }
    let c = config()?;
    let mut args = wallust_args()?;
    let theme_path = env_path("XDG_STATE_HOME")
        .unwrap_or(crate::common::home()?.join(".local/state"))
        .join("hypr/global_theme");
    let theme = text(theme_path);
    if let Some(palette) = super::appearance::palette() {
        args.extend([
            "run".into(),
            "-s".into(),
            "--palette".into(),
            palette.into(),
            owned.to_string_lossy().into(),
        ]);
    } else if theme.trim().is_empty() {
        args.extend(["run".into(), "-s".into(), owned.to_string_lossy().into()])
    } else {
        args.extend(["theme".into(), "--".into(), theme.trim().into()])
    }
    run(
        "wallust",
        &args.iter().map(String::as_str).collect::<Vec<_>>(),
    )?;
    persist(&owned, &focused()?, false)?;
    let rofi = c.join("hypr/rofi/wallust/colors-rofi.rasi");
    if rofi.is_file() {
        let original = text(&rofi);
        let color = |key: &str| {
            original.lines().find_map(|l| {
                l.trim()
                    .strip_prefix(&format!("{key}:"))
                    .map(|s| s.trim().trim_end_matches(';').to_owned())
            })
        };
        let accent = color("color13").or_else(|| color("color12"));
        let fg = color("foreground");
        let rewritten = original
            .lines()
            .map(|l| {
                let key = l.trim().split(':').next().unwrap_or("");
                if key.starts_with("selected-") {
                    if key.ends_with("-background") {
                        if let Some(ref value) = accent {
                            return format!("{key}: {value};");
                        }
                    } else if key.ends_with("-foreground")
                        && let Some(ref value) = fg
                    {
                        return format!("{key}: {value};");
                    }
                }
                l.to_owned()
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        save(rofi, rewritten)?
    }
    for (name, signal) in [
        ("waybar", "-SIGUSR2"),
        ("cava", "-SIGUSR2"),
        ("ghostty", "-SIGUSR2"),
    ] {
        let _ = run("pkill", &[signal, "-x", name]);
    }
    eval(
        "local home = os.getenv('XDG_CONFIG_HOME') or ((os.getenv('HOME') or '') .. '/.config'); pcall(dofile, home .. '/hypr/lua/decorations.lua'); pcall(dofile, home .. '/hypr/user_configs/user_decorations.lua')",
    )?;
    super::menus::rainbow_startup()?;
    Ok(())
}
pub fn sddm(args: &[String]) -> Result<()> {
    let mut apply_path = None;
    let mut effects = true;
    let mut monitor = std::env::var("SDDM_TARGET_MONITOR")
        .or_else(|_| std::env::var("HYPRLOCK_TARGET_MONITOR"))
        .ok();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--apply-file" => {
                apply_path = Some(PathBuf::from(it.next().ok_or("Missing wallpaper path")?))
            }
            "--normal" => effects = false,
            "--effects" => effects = true,
            "--monitor" => monitor = Some(it.next().ok_or("Missing monitor")?.clone()),
            value if value.starts_with("--monitor=") => monitor = Some(value[10..].into()),
            value if !value.starts_with('-') && monitor.is_none() => monitor = Some(value.into()),
            _ => return fail(format!("Unknown SDDM wallpaper option: {arg}")),
        }
    }
    let path = if let Some(path) = apply_path {
        path.canonicalize()?
    } else {
        let mut files = scan(&directory()?, &["jpg", "jpeg", "png", "webp"])?;
        let monitor = monitor.or_else(|| focused().ok());
        let mut current_paths = Vec::new();
        if effects {
            let config = config()?;
            if let Some(ref monitor) = monitor {
                current_paths.push(config.join(format!(
                    "hypr/wallpaper_effects/.wallpaper_modified_{monitor}.png"
                )));
            }
            current_paths.push(config.join("hypr/wallpaper_effects/.wallpaper_modified"));
        }
        if let Some(ref monitor) = monitor
            && let Ok(path) = current(monitor)
        {
            current_paths.push(path);
        }
        for path in current_paths.into_iter().rev().filter(|p| p.is_file()) {
            if !files.contains(&path) {
                files.insert(0, path);
            }
        }
        let Some(picked) = pick("SDDM wallpaper", || Ok(files))? else {
            return Ok(());
        };
        picked
    };
    // Stage the exact image, then use the normal sudo executable. No shell or
    // generated administrator script is involved; the desktop never restarts SDDM.
    let mut theme = "eclipse-mountain".to_owned();
    for conf in [
        PathBuf::from("/etc/sddm.conf"),
        PathBuf::from("/etc/sddm.conf.d/kde_settings.conf"),
    ] {
        for line in text(conf).lines() {
            if let Some(value) = line.trim().strip_prefix("Current=") {
                theme = value.trim().into()
            }
        }
    }
    if !theme
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        return fail("Invalid SDDM theme name");
    }
    let root = PathBuf::from("/usr/share/sddm/themes").join(theme);
    let target = if root.join("assets/background.png").is_file() {
        root.join("assets/background.png")
    } else {
        root.join("Backgrounds/default")
    };
    if !root.is_dir() {
        return fail("Configured SDDM theme is not installed");
    }
    let mut staged = tempfile::Builder::new().suffix(".png").tempfile()?;
    use std::io::Write;
    let converted = std::process::Command::new("magick")
        .arg(&path)
        .args(["-alpha", "off", "PNG:-"])
        .output()?;
    if !converted.status.success() {
        return fail("Could not prepare SDDM image");
    }
    staged.write_all(&converted.stdout)?;
    let status = std::process::Command::new("sudo")
        .args(["install", "-m", "644"])
        .arg(staged.path())
        .arg(target)
        .status()?;
    if !status.success() {
        return fail("SDDM wallpaper installation failed");
    }
    notify("SDDM", "Wallpaper updated for the next login");
    Ok(())
}
