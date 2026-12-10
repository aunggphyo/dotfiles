//! Screenshot capture, clipboard pipelines and annotation without shell pipelines.
use super::runtime::*;
use crate::common::{Result, fail};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

pub fn screenshot(args: &[String], advanced: bool) -> Result<()> {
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
            return other.map(|_| ());
        }
    };
    let geometry = if mode == "window" {
        crop_geometry(&geometry)?
    } else {
        geometry
    };
    if delay > 0. {
        std::thread::sleep(std::time::Duration::from_secs_f64(delay))
    }
    let mut cmd = Command::new("grim");
    if !geometry.trim().is_empty() {
        validate_geometry(geometry.trim())?;
        cmd.args(["-g", geometry.trim()]);
    }
    let captured = cmd.arg("-").output();
    if let Some(child) = picker.0.as_mut() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let out = captured?;
    if !out.status.success() {
        return fail(format!(
            "grim failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    if raw {
        std::io::stdout().write_all(&out.stdout)?;
        return Ok(());
    }
    pipe("wl-copy", &["--type", "image/png"], &out.stdout)?;
    if swappy {
        let mut file = tempfile::Builder::new().suffix(".png").tempfile()?;
        file.write_all(&out.stdout)?;
        let status = Command::new("swappy")
            .args(["-f"])
            .arg(file.path())
            .status()?;
        if !status.success() {
            return fail("Swappy failed");
        }
        return Ok(());
    }
    if !clipboard {
        fs::create_dir_all(&dir)?;
        let path = dir.join(filename);
        save(&path, &out.stdout)?;
        {
            let command = &after;
            if !command.is_empty() {
                launch(
                    &command[0],
                    &command[1..]
                        .iter()
                        .map(String::as_str)
                        .chain(std::iter::once(
                            path.to_str().ok_or("Invalid capture path")?,
                        ))
                        .collect::<Vec<_>>(),
                )?
            }
        }
        if !silent {
            let result = output(
                "notify-send",
                &[
                    "-e",
                    "-t",
                    "3000",
                    "-A",
                    "action1=Open",
                    "-A",
                    "action2=Delete",
                    "Screenshot saved",
                    &path.to_string_lossy(),
                ],
            )
            .unwrap_or_default();
            match result.trim() {
                "action1" => launch("xdg-open", &[&path.to_string_lossy()])?,
                "action2" => fs::remove_file(path)?,
                _ => {}
            }
        }
    } else if !silent {
        notify("Screenshot", "Copied to clipboard")
    }
    let _ = own(&["sounds", "--screenshot"]);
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
    loop {
        let list = output("cliphist", &["list"])?;
        let theme = config()?.join("hypr/rofi/config-clipboard.rasi");
        let mut child = Command::new("rofi")
            .args([
                "-i",
                "-dmenu",
                "-no-custom",
                "-kb-custom-1",
                "Control-Delete",
                "-kb-custom-2",
                "Alt-Delete",
                "-config",
            ])
            .arg(theme)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        child
            .stdin
            .take()
            .ok_or("No menu input")?
            .write_all(list.as_bytes())?;
        let out = child.wait_with_output()?;
        match out.status.code() {
            Some(1) => return Ok(()),
            Some(10) => {
                pipe("cliphist", &["delete"], &out.stdout)?;
            }
            Some(11) => {
                run("cliphist", &["wipe"])?;
                let _ = run("wl-copy", &["--clear"]);
            }
            Some(0) => {
                if out.stdout.is_empty() {
                    return Ok(());
                }
                let decoded = pipe("cliphist", &["decode"], &out.stdout)?;
                let label = String::from_utf8_lossy(&out.stdout);
                let mime = [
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
                .find(|(ext, _)| {
                    label.contains("[[ binary data") && label.contains(&format!(" {ext} "))
                })
                .map(|(_, mime)| mime);
                let args = if let Some(mime) = mime {
                    vec!["--type", mime]
                } else {
                    vec![]
                };
                pipe("wl-copy", &args, &decoded)?;
                return Ok(());
            }
            _ => return fail("Clipboard menu failed"),
        }
    }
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
