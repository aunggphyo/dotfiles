//! Screenshot capture, clipboard pipelines and annotation without shell pipelines.
use super::runtime::*;
use crate::common::{Result, fail};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

struct ScreenshotTiming {
    enabled: bool,
    start: Instant,
    previous: Instant,
    trace_file: Option<fs::File>,
}

impl ScreenshotTiming {
    fn new() -> Self {
        let start = Instant::now();
        let enabled = std::env::var("ARCH_SCREENSHOT_TRACE").as_deref() == Ok("1");
        Self {
            enabled,
            start,
            previous: start,
            trace_file: enabled
                .then(|| env_path("ARCH_SCREENSHOT_TRACE_FILE"))
                .flatten()
                .and_then(|path| {
                    fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(path)
                        .ok()
                }),
        }
    }

    fn mark(&mut self, stage: &str) {
        let now = Instant::now();
        if self.enabled {
            let line = format!(
                "arch-screenshot pid={} stage={stage} stage_us={} elapsed_us={} mono_us={}\n",
                std::process::id(),
                now.duration_since(self.previous).as_micros(),
                now.duration_since(self.start).as_micros(),
                gio::glib::monotonic_time()
            );
            eprint!("{line}");
            if let Some(file) = &mut self.trace_file {
                let _ = file.write_all(line.as_bytes());
            }
        }
        self.previous = now;
    }
}

pub fn screenshot(args: &[String], advanced: bool) -> Result<()> {
    let mut timing = ScreenshotTiming::new();
    if advanced && !args.iter().any(|s| matches!(s.as_str(), "-m" | "--mode")) {
        return fail("hyprshot requires -m output, -m window or -m region");
    }
    if !advanced && args.is_empty() {
        return fail("Specify --now, --area, --win, --active, --in5, --in10 or --swappy");
    }
    let mut mode = "output".to_owned();
    let mut active = false;
    let mut monitor = None;
    let mut clipboard = false;
    let mut raw = false;
    let mut silent = false;
    let mut freeze = false;
    let mut swappy = false;
    let mut delay: f64 = 0.;
    let mut after = vec![];
    let pictures = env_path("XDG_PICTURES_DIR")
        .or_else(|| {
            output("xdg-user-dir", &["PICTURES"])
                .ok()
                .map(PathBuf::from)
        })
        .unwrap_or(crate::common::home()?.join("Pictures"));
    let mut dir = env_path("HYPRSHOT_DIR").unwrap_or(pictures.join("Screenshots"));
    let mut filename = format!(
        "Screenshot_{}_{}.png",
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis(),
        std::process::id()
    );
    let mut it = args.iter();
    if !advanced {
        let action = action(
            args,
            "now",
            &[
                "now", "in5", "in10", "win", "area", "active", "swappy", "swapp", "swap",
            ],
        )?;
        match action {
            "in5" => delay = 5.,
            "in10" => delay = 10.,
            "win" | "active" => {
                mode = "window".into();
                active = true
            }
            "area" => mode = "region".into(),
            "swappy" | "swapp" | "swap" => {
                mode = "region".into();
                swappy = true
            }
            _ => {}
        }
    } else {
        while let Some(flag) = it.next() {
            match flag.as_str() {
                "-m" | "--mode" => {
                    let value = it.next().ok_or("Missing capture mode")?;
                    match value.as_str() {
                        "region" | "window" | "output" => mode = value.clone(),
                        "active" => active = true,
                        _ => monitor = Some(value.clone()),
                    }
                }
                "-o" | "--output-folder" => {
                    dir = PathBuf::from(it.next().ok_or("Missing output folder")?)
                }
                "-f" | "--filename" => filename = it.next().ok_or("Missing filename")?.clone(),
                "-D" | "--delay" => delay = it.next().ok_or("Missing delay")?.parse()?,
                "--clipboard-only" => clipboard = true,
                "-r" | "--raw" => raw = true,
                "-s" | "--silent" => silent = true,
                "-z" | "--freeze" => freeze = true,
                "-d" | "--debug" => {}
                "-t" | "--notif-timeout" => {
                    let _: u64 = it.next().ok_or("Missing notification timeout")?.parse()?;
                }
                "--" => {
                    after.extend(it.cloned());
                    break;
                }
                _ => return fail(format!("Unknown screenshot option: {flag}")),
            }
        }
    }
    if !delay.is_finite() || !(0.0..=3600.0).contains(&delay) {
        return fail("Invalid screenshot delay");
    }
    if PathBuf::from(&filename)
        .file_name()
        .and_then(|name| name.to_str())
        != Some(filename.as_str())
    {
        return fail("Screenshot filename must be a single filename");
    }
    timing.mark("arguments");
    let mut picker = ChildGuard(if freeze && exists("hyprpicker") {
        Some(spawn("hyprpicker", &["-r", "-z"])?)
    } else {
        None
    });
    let geometry = (|| -> Result<Option<String>> {
        match mode.as_str() {
            "region" => Ok(output("slurp", &["-d"])
                .ok()
                .filter(|s| !s.trim().is_empty())),
            "window" => {
                if active {
                    let window = hypr(&["activewindow"])?;
                    return Ok(Some(window_geometry(&window)?));
                }
                let clients = hypr(&["clients"])?;
                let monitors = hypr(&["monitors"])?;
                let visible: Vec<_> = array(&monitors)
                    .iter()
                    .map(|m| m["activeWorkspace"]["id"].clone())
                    .collect();
                let boxes = array(&clients)
                    .iter()
                    .filter(|c| visible.contains(&c["workspace"]["id"]))
                    .map(window_geometry)
                    .collect::<Result<Vec<_>>>()?;
                Ok(pipe("slurp", &["-r"], (boxes.join("\n") + "\n").as_bytes())
                    .ok()
                    .and_then(|s| String::from_utf8(s).ok())
                    .map(|s| s.trim().into()))
            }
            _ => {
                if active || monitor.is_some() {
                    let monitors = hypr(&["monitors"])?;
                    let m = array(&monitors)
                        .iter()
                        .find(|m| {
                            monitor
                                .as_ref()
                                .map_or(m["focused"] == true, |name| strv(m, "name") == name)
                        })
                        .ok_or("No selected monitor")?;
                    let scale = m["scale"].as_f64().filter(|s| *s > 0.).unwrap_or(1.);
                    let (mut w, mut h) = (
                        m["width"].as_f64().unwrap_or(0.),
                        m["height"].as_f64().unwrap_or(0.),
                    );
                    if m["transform"].as_u64().unwrap_or(0) % 2 == 1 {
                        std::mem::swap(&mut w, &mut h)
                    }
                    Ok(Some(format!(
                        "{},{} {}x{}",
                        m["x"],
                        m["y"],
                        (w / scale).round() as i64,
                        (h / scale).round() as i64
                    )))
                } else if advanced {
                    Ok(output("slurp", &["-o", "-r"]).ok())
                } else {
                    Ok(Some(String::new()))
                }
            }
        }
    })();
    let geometry = match geometry {
        Ok(Some(geometry)) => geometry,
        other => {
            if let Some(child) = picker.0.as_mut() {
                let _ = child.kill();
                let _ = child.wait();
            }
            timing.mark("cancelled_or_selection_failed");
            return other.map(|_| ());
        }
    };
    timing.mark("selection");
    let geometry = if mode == "window" {
        crop_geometry(&geometry)?
    } else {
        geometry
    };
    timing.mark("geometry");
    if delay > 0. {
        std::thread::sleep(std::time::Duration::from_secs_f64(delay))
    }
    timing.mark("requested_delay");
    let mut cmd = Command::new("grim");
    // Lossless level 1 avoids CPU-heavy level-6 encoding before feedback.
    cmd.args(["-l", "1"]);
    if !geometry.trim().is_empty() {
        validate_geometry(geometry.trim())?;
        cmd.args(["-g", geometry.trim()]);
    }
    let captured = cmd.arg("-").output();
    timing.mark("capture");
    if let Some(child) = picker.0.as_mut() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let out = captured?;
    timing.mark("freeze_cleanup");
    if !out.status.success() {
        timing.mark("capture_failed");
        return fail(format!(
            "grim failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    if out.stdout.is_empty() {
        timing.mark("capture_failed");
        return fail("grim returned an empty screenshot");
    }
    if raw {
        std::io::stdout().write_all(&out.stdout)?;
        timing.mark("raw_output");
        return Ok(());
    }
    if swappy || clipboard {
        let mut file = tempfile::Builder::new().suffix(".png").tempfile()?;
        file.write_all(&out.stdout)?;
        timing.mark("temporary_save");
        if !silent {
            crate::notify::client::play_sound("screenshot");
            timing.mark("sound_request");
        }
        let copied = screenshot_clipboard(file.reopen()?);
        timing.mark("clipboard");
        copied?;
        if swappy {
            let status = Command::new("swappy")
                .args(["-f"])
                .arg(file.path())
                .status()?;
            timing.mark("annotation");
            if !status.success() {
                return fail("Swappy failed");
            }
        } else {
            screenshot_feedback(None, silent, &mut timing);
        }
        timing.mark("complete");
        return Ok(());
    }

    fs::create_dir_all(&dir)?;
    let path = dir.join(filename);
    save(&path, &out.stdout)?;
    // Open the fully written file before notification actions can delete its name.
    let clipboard_source = fs::File::open(&path);
    timing.mark("save");
    screenshot_feedback(Some(&path), silent, &mut timing);
    let copied = clipboard_source
        .map_err(Into::into)
        .and_then(screenshot_clipboard);
    timing.mark("clipboard");
    copied?;
    if !after.is_empty() {
        launch(
            &after[0],
            &after[1..]
                .iter()
                .map(String::as_str)
                .chain(std::iter::once(
                    path.to_str().ok_or("Invalid capture path")?,
                ))
                .collect::<Vec<_>>(),
        )?;
    }
    timing.mark("after_command");
    timing.mark("complete");
    Ok(())
}

fn screenshot_clipboard(source: fs::File) -> Result<()> {
    // wl-copy forks a clipboard owner. That child must not inherit output pipes
    // which wait_with_output (or the caller of arch) would keep waiting to close.
    let status = Command::new("wl-copy")
        .args(["--type", "image/png"])
        .stdin(Stdio::from(source))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if !status.success() {
        return fail(format!("wl-copy failed: {status}"));
    }
    Ok(())
}

fn screenshot_feedback(path: Option<&Path>, silent: bool, timing: &mut ScreenshotTiming) {
    if let Some(path) = path.filter(|_| !silent) {
        match crate::notify::client::screenshot(path) {
            Ok(true) => {
                timing.mark("notification_native");
                return;
            }
            Ok(false) => {}
            Err(error) => {
                eprintln!("arch: screenshot notification: {error}");
                // Delivery may already have happened; do not duplicate it.
                timing.mark("notification_native_failed");
                return;
            }
        }
    }
    if silent {
        return;
    }
    let spawned = (|| -> Result<()> {
        let mut command = if let Some(path) = path {
            // A small native worker keeps Open/Delete alive for the notification
            // lifetime; none of its descriptors keep the capture process open.
            let mut command = Command::new(std::env::current_exe()?);
            command.arg("__screenshot-notify").arg(path);
            command
        } else {
            let mut command = Command::new("notify-send");
            command.args([
                "-u",
                "low",
                "-a",
                "Arch",
                "-i",
                crate::icons::symbolic("edit-copy-symbolic"),
                "-h",
                "boolean:suppress-sound:true",
                "Screenshot",
                "Copied to clipboard",
            ]);
            command
        };
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(())
    })();
    if let Err(error) = spawned {
        eprintln!("arch: screenshot notification could not start: {error}");
        timing.mark("notification_spawn_failed");
    } else {
        timing.mark("notification_spawn");
    }
}

pub(crate) fn screenshot_notification(args: &[String]) -> Result<()> {
    let [path] = args else {
        return fail("Screenshot notification worker requires one saved path");
    };
    let mut timing = ScreenshotTiming::new();
    let filename = Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("Screenshot");
    let mut child = Command::new("notify-send")
        .args([
            "-t",
            "3000",
            "--id-fd=1",
            "-A",
            "folder=Open Folder",
            "-A",
            "action1=Open",
            "-A",
            "action2=Delete",
            "-i",
            crate::icons::symbolic("camera-photo-symbolic"),
            "--category=screenshot.saved",
            "--",
            "Screenshot saved",
            &gio::glib::markup_escape_text(filename),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    timing.mark("notification_submit");
    let output = child.stdout.take().ok_or("No notification action stream")?;
    for line in BufReader::new(output).lines() {
        let line = line?;
        match line.trim() {
            "folder" => {
                let folder = Path::new(path)
                    .parent()
                    .and_then(Path::to_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(".");
                launch("xdg-open", &[folder])?;
            }
            "action1" => launch("xdg-open", &[path])?,
            "action2" => fs::remove_file(path)?,
            id if id.parse::<u32>().is_ok() => timing.mark("notification_delivered"),
            _ => {}
        }
    }
    let status = child.wait()?;
    timing.mark("notification_closed");
    if !status.success() {
        return fail(format!("Screenshot notification failed: {status}"));
    }
    Ok(())
}
fn window_geometry(window: &serde_json::Value) -> Result<String> {
    let x = window["at"][0]
        .as_i64()
        .ok_or("No active window geometry")?;
    let y = window["at"][1]
        .as_i64()
        .ok_or("No active window geometry")?;
    let w = window["size"][0]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or("Invalid window width")?;
    let h = window["size"][1]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or("Invalid window height")?;
    Ok(format!("{x},{y} {w}x{h}"))
}
fn validate_geometry(value: &str) -> Result<()> {
    let re = regex_lite::Regex::new(r"^-?[0-9]+,-?[0-9]+ [1-9][0-9]*x[1-9][0-9]*$")?;
    if !re.is_match(value) {
        return fail("Invalid screenshot geometry");
    };
    Ok(())
}

pub fn clipboard() -> Result<()> {
    use super::spotlight::{self, Row};

    let selected = spotlight::open(
        "clipboard",
        || {
            let version = output("cliphist", &["version"]).ok()?;
            version
                .lines()
                .find_map(|line| line.strip_prefix("db-path\t"))
                .map(PathBuf::from)
                .filter(|path| path.is_absolute() && path.to_str().is_some())
        },
        || {
            Ok(output("cliphist", &["list"])?
                .lines()
                .filter_map(|line| {
                    let (id, preview) = line.split_once('\t')?;
                    let binary = preview.starts_with("[[ binary data");
                    let mime = clipboard_image_mime(preview);
                    let link = preview.starts_with("https://") || preview.starts_with("http://");
                    let (icon, kind) = if mime.is_some() {
                        ("image", "Image")
                    } else if binary {
                        ("file-input", "Binary data")
                    } else if link {
                        ("external-link", "Link")
                    } else {
                        ("clipboard", "Text")
                    };
                    let (label, detail) = if binary {
                        let metadata = preview
                            .trim_start_matches("[[ binary data")
                            .trim_end_matches(" ]]")
                            .trim();
                        (kind, metadata)
                    } else {
                        (preview, kind)
                    };
                    Some(Row {
                        label: label.into(),
                        icon,
                        detail: detail.into(),
                        key: id.into(),
                        value: format!("{line}\n"),
                        ..Row::default()
                    })
                })
                .collect())
        },
        |action, row| {
            if let Some(row) = row {
                pipe("cliphist", &["delete"], row.value.as_bytes())?;
            } else if action == "clear" {
                run("cliphist", &["wipe"])?;
                let _ = run("wl-copy", &["--clear"]);
            }
            Ok(())
        },
    )?;

    if let Some(row) = selected {
        let decoded = pipe("cliphist", &["decode"], row.value.as_bytes())?;
        let args = clipboard_image_mime(&row.value).map(|mime| ["--type", mime]);
        pipe(
            "wl-copy",
            args.as_ref().map_or(&[], |args| args.as_slice()),
            &decoded,
        )?;
    }
    Ok(())
}

fn clipboard_image_mime(label: &str) -> Option<&'static str> {
    if !label.contains("[[ binary data") {
        return None;
    }
    [
        ("png", "image/png"),
        ("jpeg", "image/jpeg"),
        ("jpg", "image/jpeg"),
        ("gif", "image/gif"),
        ("webp", "image/webp"),
        ("bmp", "image/bmp"),
        ("tiff", "image/tiff"),
        ("svg", "image/svg+xml"),
    ]
    .into_iter()
    .find(|(ext, _)| label.contains(&format!(" {ext} ")))
    .map(|(_, mime)| mime)
}

fn crop_geometry(geometry: &str) -> Result<String> {
    validate_geometry(geometry)?;
    let (position, size) = geometry.split_once(' ').ok_or("Invalid geometry")?;
    let (x, y) = position.split_once(',').ok_or("Invalid position")?;
    let (w, h) = size.split_once('x').ok_or("Invalid size")?;
    let (x, y, w, h) = (
        x.parse::<i64>()?,
        y.parse::<i64>()?,
        w.parse::<i64>()?,
        h.parse::<i64>()?,
    );
    let monitors = hypr(&["monitors"])?;
    let mut bounds = None;
    for m in array(&monitors) {
        let scale = m["scale"]
            .as_f64()
            .filter(|v| *v > 0.)
            .ok_or("Invalid monitor scale")?;
        let (mut w, mut h) = (
            m["width"].as_f64().ok_or("Missing monitor width")?,
            m["height"].as_f64().ok_or("Missing monitor height")?,
        );
        if m["transform"].as_u64().unwrap_or(0) % 2 == 1 {
            std::mem::swap(&mut w, &mut h);
        }
        let (mx, my) = (
            m["x"].as_i64().ok_or("Missing monitor X")?,
            m["y"].as_i64().ok_or("Missing monitor Y")?,
        );
        let b = (
            mx,
            my,
            mx + (w / scale).round() as i64,
            my + (h / scale).round() as i64,
        );
        bounds = Some(match bounds {
            None => b,
            Some((l, t, r, bottom)) => (mx.min(l), my.min(t), b.2.max(r), b.3.max(bottom)),
        });
    }
    let (left, top, right, bottom) = bounds.ok_or("No monitor bounds")?;
    let (nx, ny) = (x.max(left), y.max(top));
    let (nw, nh) = ((x + w).min(right) - nx, (y + h).min(bottom) - ny);
    if nw <= 0 || nh <= 0 {
        return fail("Window is outside the visible monitors");
    }
    Ok(format!("{nx},{ny} {nw}x{nh}"))
}
