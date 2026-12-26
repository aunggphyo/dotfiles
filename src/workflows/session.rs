//! Session lifecycle and launchers. Commands are spawned with argv, never eval.
use super::runtime::*;
use crate::common::{Result, fail};
use std::{
    env, fs,
    path::Path,
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

// In Auto preference order. Each entry has its executable and display name.
pub(super) const DEFAULT_TERMINAL: &str = "ghostty";
const DROPDOWN_CLASS: &str = "com.mitchellh.ghostty.dropterm";
pub(super) const TERMINALS: &[(&str, &str)] = &[
    (DEFAULT_TERMINAL, "Ghostty"),
    ("alacritty", "Alacritty"),
    ("wezterm", "WezTerm"),
    ("konsole", "Konsole"),
    ("gnome-terminal", "GNOME Terminal"),
    ("foot", "Foot"),
];

pub(super) fn launch_terminal(program: &str, options: &[&str], payload: &[&str]) -> Result<()> {
    launch(program, &terminal_args(program, options, payload))
}

pub(super) fn terminal_args<'a>(
    program: &str,
    options: &[&'a str],
    payload: &[&'a str],
) -> Vec<&'a str> {
    let mut args = options.to_vec();
    if !payload.is_empty() {
        match Path::new(program).file_name().and_then(|s| s.to_str()) {
            Some("wezterm") => args.extend(["start", "--"]),
            Some("gnome-terminal") => args.push("--"),
            Some("foot") => {}
            _ => args.push("-e"),
        }
        args.extend_from_slice(payload);
    }
    args
}

pub fn terminal(args: &[String]) -> Result<()> {
    let requested = args.first().map(String::as_str).unwrap_or("");
    let requested = if requested.starts_with('$') {
        env::var("TERMINAL").unwrap_or_else(|_| DEFAULT_TERMINAL.into())
    } else {
        requested.into()
    };
    let payload = if args.len() > 1 {
        words(&args[1])?
    } else {
        vec![]
    };
    let payload: Vec<_> = payload.iter().map(String::as_str).collect();
    select_and_launch(&requested, &payload, launch_terminal)
}

pub(crate) fn launch_update_terminal(script: &Path) -> Result<()> {
    let requested = env::var("TERMINAL").unwrap_or_else(|_| DEFAULT_TERMINAL.into());
    let script = script.to_str().ok_or("Invalid installer path")?;
    // Quick Settings runs inside arch-notify.service. Restarting that unit kills
    // its entire control group, so move the terminal itself into a separate scope.
    select_and_launch(
        &requested,
        &["/usr/bin/bash", script, "--update-if-needed"],
        |program, options, payload| {
            let mut args = vec!["--user", "--scope", "--collect", "--quiet", "--", program];
            args.extend(terminal_args(program, options, payload));
            launch("systemd-run", &args)
        },
    )
}

fn select_and_launch(
    requested: &str,
    payload: &[&str],
    start: impl Fn(&str, &[&str], &[&str]) -> Result<()>,
) -> Result<()> {
    for candidate in std::iter::once(requested).chain(TERMINALS.iter().map(|t| t.0)) {
        let argv = words(candidate)?;
        let Some((program, options)) = argv.split_first() else {
            continue;
        };
        if exists(program)
            && start(
                program,
                &options.iter().map(String::as_str).collect::<Vec<_>>(),
                payload,
            )
            .is_ok()
        {
            return Ok(());
        }
    }
    fail("No configured terminal could be launched")
}
pub fn files(args: &[String]) -> Result<()> {
    let requested = args.first().map(String::as_str).unwrap_or("");
    let requested = if requested.starts_with('$') {
        env::var("FILE_MANAGER").unwrap_or_else(|_| "thunar".into())
    } else {
        requested.into()
    };
    for candidate in [requested.as_str(), "thunar", "nautilus"] {
        let argv = words(candidate)?;
        if !argv.is_empty()
            && exists(&argv[0])
            && launch(
                &argv[0],
                &argv[1..].iter().map(String::as_str).collect::<Vec<_>>(),
            )
            .is_ok()
        {
            return Ok(());
        }
    }
    fail("No configured file manager could be launched")
}
pub fn launcher() -> Result<()> {
    let _lock = lock("application-launcher")?;
    if popup_command("launcher", serde_json::json!([]))?.is_some() {
        return Ok(());
    }
    let path = config()?.join("quickshell/app_launcher/shell.qml");
    if status(
        "qs",
        &[
            "ipc",
            "-p",
            &path.to_string_lossy(),
            "call",
            "launcher",
            "toggle",
        ],
    ) {
        return Ok(());
    }
    // Close an older running configuration which does not expose launcher IPC.
    let _ = status("qs", &["kill", "-p", &path.to_string_lossy()]);
    if status("pgrep", &["-x", "rofi"]) {
        run("pkill", &["-x", "rofi"])?;
        return Ok(());
    }
    launch("qs", &["-d", "-n", "-p", &path.to_string_lossy()])
}
pub fn overview() -> Result<()> {
    if status(
        "qs",
        &["ipc", "-c", "overview", "call", "overview", "toggle"],
    ) {
        return Ok(());
    }
    if Command::new("qs")
        .args([
            "-d",
            "-n",
            "--log-rules",
            "qt.qpa.wayland.textinput.warning=false",
            "-c",
            "overview",
        ])
        .env("ARCH_OVERVIEW_OPEN", "1")
        .status()
        .is_ok_and(|status| status.success())
    {
        return Ok(());
    }
    fail("Quickshell overview is unavailable; check qs and the overview configuration")
}
pub fn hyprview(args: &[String], select: bool) -> Result<()> {
    let choices = [
        "smartgrid",
        "justified",
        "masonry",
        "bands",
        "hero",
        "spiral",
        "satellite",
        "staggered",
        "columnar",
        "vortex",
        "random",
    ];
    let path = config()?.join("hypr/user_configs/hyprview-layout.conf");
    let saved = text(&path);
    let mut value = args.first().map(String::as_str).unwrap_or(saved.trim());
    if !choices.contains(&value) {
        value = "smartgrid"
    }
    if select {
        if let Some(i) = menu(
            "Hyprview layout",
            &choices.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            "config-edit.rasi",
        )? {
            save(path, format!("{}\n", choices[i]))?;
            notify("Hyprview layout", choices[i])
        }
        return Ok(());
    }
    if !status(
        "qs",
        &[
            "-c",
            "qs_hyprview",
            "ipc",
            "call",
            "expose",
            "toggle",
            value,
        ],
    ) {
        let shell = config()?.join("quickshell/qs_hyprview");
        let status = Command::new("qs")
            .args([
                "-d",
                "-n",
                "--log-rules",
                "qt.qpa.wayland.textinput.warning=false",
                "-p",
            ])
            .arg(shell)
            .env("ARCH_EXPOSE_LAYOUT", value)
            .status()?;
        if !status.success() {
            return fail(format!("Quickshell Expose could not start: {status}"));
        }
    }
    Ok(())
}
pub fn dock(args: &[String]) -> Result<()> {
    let a = action(
        args,
        "toggle",
        &[
            "toggle",
            "restart",
            "start",
            "activate",
            "stop",
            "deactivate",
            "on",
            "off",
        ],
    )?;
    let _lock = lock("dock")?;
    let running = status("pgrep", &["-f", "nwg-dock-hyprland"]);
    let stop = matches!(a, "restart" | "stop" | "deactivate" | "off") || (a == "toggle" && running);
    if stop {
        let _ = run("pkill", &["-f", "nwg-dock-hyprland"]);
    }
    if matches!(a, "stop" | "deactivate" | "off") || (a == "toggle" && running) {
        return Ok(());
    }
    if !running || a == "restart" {
        let cmd = format!("'{}' rofilauncher", env::current_exe()?.display());
        launch(
            "nwg-dock-hyprland",
            &[
                "-p",
                "bottom",
                "-x",
                "-i",
                "32",
                "-g",
                DROPDOWN_CLASS,
                "-mb",
                "7",
                "-mt",
                "7",
                "-c",
                &cmd,
            ],
        )?
    }
    Ok(())
}
pub fn idle(args: &[String]) -> Result<()> {
    let a = action(args, "start", &["start", "dedupe-only", "d"])?;
    let _lock = lock("idle")?;
    if a == "start" && !status("pgrep", &["-x", "hypridle"]) {
        if status("systemctl", &["--user", "cat", "hypridle.service"]) {
            run("systemctl", &["--user", "start", "hypridle.service"])?
        } else {
            launch("hypridle", &[])?
        }
        sleep(150)
    }
    let pids = output("pgrep", &["-x", "hypridle"]).unwrap_or_default();
    let mut pids: Vec<_> = pids
        .split_whitespace()
        .filter_map(|s| s.parse::<u32>().ok())
        .collect();
    pids.sort_unstable();
    let keep = pids
        .iter()
        .copied()
        .find(|pid| text(format!("/proc/{pid}/cgroup")).contains("hypridle.service"))
        .or_else(|| pids.first().copied());
    for pid in pids {
        if Some(pid) != keep {
            let _ = run("kill", &["-TERM", &pid.to_string()]);
        }
    }
    Ok(())
}
pub fn lockscreen() -> Result<()> {
    let _ = run("pkill", &["-x", "wlogout"]);
    if status("pgrep", &["-x", "hypridle"]) {
        run("loginctl", &["lock-session"])?
    } else {
        if !status("pgrep", &["-x", "hyprlock"]) {
            background(&["__session-lock"])?;
        }
        let _ = run("loginctl", &["lock-session"]);
    }
    let _ = background(&["weather"]);
    Ok(())
}
pub fn logout() -> Result<()> {
    let _ = run("pkill", &["-x", "wlogout"]);
    for args in [
        &["dispatch", "hl.dsp.exit()"][..],
        &["dispatch", "exit"][..],
    ] {
        if status("hyprctl", args) {
            for _ in 0..20 {
                if !status("pgrep", &["-x", "Hyprland"]) {
                    return Ok(());
                }
                sleep(100)
            }
        }
    }
    if exists("hyprshutdown") && status("timeout", &["-k", "1", "2", "hyprshutdown", "--no-fork"]) {
        return Ok(());
    }
    if let Ok(id) = env::var("XDG_SESSION_ID") {
        let service = output(
            "loginctl",
            &["show-session", &id, "-p", "Service", "--value"],
        )
        .unwrap_or_default();
        if !service.starts_with("sddm") && status("loginctl", &["terminate-session", &id]) {
            return Ok(());
        }
    }
    let uid = output("id", &["-u"])?;
    if status("pkill", &["-u", &uid, "-x", "-TERM", "Hyprland"]) {
        return Ok(());
    }
    fail("Could not end the Hyprland session")
}

fn power_layer_pid(layers: &serde_json::Value) -> Option<rustix::process::Pid> {
    layers
        .as_object()?
        .values()
        .filter_map(|output| output["levels"].as_object())
        .flat_map(|levels| levels.values())
        .flat_map(array)
        .find(|layer| layer["namespace"] == "logout_dialog")
        .and_then(|layer| layer["pid"].as_u64())
        .and_then(|pid| i32::try_from(pid).ok())
        .and_then(rustix::process::Pid::from_raw)
}

pub fn power_menu() -> Result<()> {
    // Serialize from before the monitor query through child exit. A second
    // request during startup is ignored. A mapped menu still toggles closed.
    let guard = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(runtime()?.join("arch-wlogout.lock"))?;
    let starting = match guard.try_lock() {
        Ok(()) => false,
        Err(fs::TryLockError::WouldBlock) => true,
        Err(fs::TryLockError::Error(err)) => return Err(err.into()),
    };
    let [monitors, cursor, layers] = popup_geometry()?;
    if let Some(pid) = power_layer_pid(&layers) {
        // Target only the mapped wlogout in this compositor session.
        if text(format!("/proc/{pid}/comm")).trim() == "wlogout" {
            rustix::process::kill_process(pid, rustix::process::Signal::TERM)?;
            return Ok(());
        }
    }
    if starting {
        return Ok(());
    }
    // Waybar selects the output only. Center the grid inside wlogout's
    // full-output layer, independent of the bar's position and size.
    let (index, width, height) = if let Ok(anchor) =
        crate::waybar::popup::placement(&monitors, &cursor, &layers)
    {
        let index = array(&monitors)
            .iter()
            .position(|m| m["name"] == anchor.screen)
            .ok_or("Missing power menu output")?;
        (index, anchor.width, anchor.height)
    } else {
        let (index, m) = array(&monitors)
            .iter()
            .enumerate()
            .find(|(_, m)| m["focused"] == true)
            .ok_or("No focused monitor")?;
        let scale = m["scale"].as_f64().filter(|v| *v > 0.).unwrap_or(1.);
        let mut w = (m["width"].as_f64().ok_or("Missing monitor width")? / scale).round() as i32;
        let mut h = (m["height"].as_f64().ok_or("Missing monitor height")? / scale).round() as i32;
        if m["transform"].as_i64().unwrap_or(0) % 2 != 0 {
            std::mem::swap(&mut w, &mut h);
        }
        (index, w, h)
    };
    let horizontal = (width - 640).max(0);
    let vertical = (height - 360).max(0);
    let (left, top) = (horizontal / 2, vertical / 2);
    let (right, bottom) = (horizontal - left, vertical - top);
    let config = config()?.join("wlogout");
    let mut command = Command::new("wlogout");
    let style = super::power_assets::configure(&mut command, &config);
    let mut child = command
        .args([
            "--protocol",
            "layer-shell",
            "--no-span",
            "--primary-monitor",
            &index.to_string(),
            "-b",
            "3",
            "-c",
            "10",
            "-r",
            "10",
            "-L",
            &left.to_string(),
            "-R",
            &right.to_string(),
            "-T",
            &top.to_string(),
            "-B",
            &bottom.to_string(),
            "-l",
            &config.join("layout").to_string_lossy(),
            "-C",
            &style.to_string_lossy(),
        ])
        .spawn()?;
    let _tooltip = crate::waybar::tooltips::Guard::acquire("custom-power").ok();
    if child.wait()?.success() {
        Ok(())
    } else {
        fail("Power menu exited unsuccessfully")
    }
}

pub fn waybar(args: &[String]) -> Result<()> {
    let a = action(args, "start", &["start", "restart", "r"])?;
    crate::waybar::tooltips::install()?;
    let _lock = lock("waybar")?;
    let result = start_waybar(a);
    // The optional GTK cache must never delay or prevent Waybar from mapping.
    let _ = super::power_assets::prepare();
    result
}

fn start_waybar(a: &str) -> Result<()> {
    let bar_config = super::displays::waybar_config()?;
    let standard = config()?.join("waybar/config");
    let service = bar_config == standard
        && status(
            "systemctl",
            &["--user", "is-enabled", "--quiet", "waybar.service"],
        );
    if service {
        return run(
            "systemctl",
            &[
                "--user",
                if a == "start" { "start" } else { "restart" },
                "waybar.service",
            ],
        );
    }
    let running = status("pgrep", &["-x", "waybar"]) || status("pgrep", &["-x", ".waybar-wrapped"]);
    if a == "start" && running {
        return Ok(());
    }
    for name in ["waybar", ".waybar-wrapped"] {
        if status("pgrep", &["-x", name]) {
            let _ = run("pkill", &["-INT", "-x", name]);
            for _ in 0..10 {
                if !status("pgrep", &["-x", name]) {
                    break;
                }
                sleep(50)
            }
            if status("pgrep", &["-x", name]) {
                run("pkill", &["-KILL", "-x", name])?
            }
        }
    }
    let style = config()?.join("waybar/style.css");
    let binary = if exists(".waybar-wrapped") {
        ".waybar-wrapped"
    } else {
        "waybar"
    };
    let mut child = Command::new(binary)
        .args([
            "-c",
            &bar_config.to_string_lossy(),
            "-s",
            &style.to_string_lossy(),
        ])
        .env("GTK_MODULES", crate::waybar::tooltips::modules()?)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    sleep(100);
    if let Some(exit) = child.try_wait()?
        && !exit.success()
    {
        return fail(format!("Waybar exited with {exit}"));
    }
    Ok(())
}
pub fn refresh(bar: bool) -> Result<()> {
    let _ = run("pkill", &["-x", "rofi"]);
    if bar {
        restart_bar_detached()?;
    }
    if status("systemctl", &["--user", "cat", "arch-notify.service"]) {
        run("systemctl", &["--user", "start", "arch-notify.service"])?
    } else if !status("pgrep", &["-f", "arch notifyd"]) {
        launch("arch", &["notifyd"])?
    }
    let arch = std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "arch".into());
    let _ = spawn(&arch, &["notify-client", "-R", "-rs"]);
    if status("pgrep", &["-f", "nwg-dock-hyprland"]) {
        dock(&["restart".into()])?
    }
    let _ = super::menus::rainbow_startup();
    Ok(())
}
pub fn polkit() -> Result<()> {
    let _lock = lock("polkit")?;
    if status(
        "pgrep",
        &[
            "-f",
            "hyprpolkitagent|polkit-gnome-authentication-agent-1|polkit-kde-authentication-agent-1|xfce-polkit|mate-polkit",
        ],
    ) {
        return Ok(());
    }
    if status("systemctl", &["--user", "cat", "hyprpolkitagent.service"]) {
        return run("systemctl", &["--user", "start", "hyprpolkitagent.service"]);
    }
    let mut candidates = vec![
        "/usr/libexec/hyprpolkitagent".into(),
        "/usr/lib/hyprpolkitagent".into(),
        "/usr/lib/hyprpolkitagent/hyprpolkitagent".into(),
        "/usr/bin/xfce-polkit".into(),
        "/usr/lib/polkit-gnome/polkit-gnome-authentication-agent-1".into(),
        "/usr/lib/polkit-kde-authentication-agent-1".into(),
    ];
    if Path::new("/nix/store").is_dir() {
        for dir in fs::read_dir("/nix/store")? {
            let dir = dir?.path();
            for file in [
                "bin/xfce4-polkit",
                "libexec/polkit-gnome-authentication-agent-1",
            ] {
                let path = dir.join(file);
                if path.is_file() {
                    candidates.push(path.to_string_lossy().into_owned())
                }
            }
        }
    }
    for candidate in candidates {
        if Path::new(&candidate).is_file() {
            Command::new(candidate)
                .env("QT_QUICK_CONTROLS_STYLE", "Basic")
                .env("QT_STYLE_OVERRIDE", "Fusion")
                .env("QT_QPA_PLATFORM", "wayland")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            return Ok(());
        }
    }
    fail("No Polkit authentication agent is installed")
}
pub fn portals() -> Result<()> {
    let _lock = lock("portals")?;
    let units = [
        "xdg-desktop-portal-hyprland.service",
        "xdg-desktop-portal-gtk.service",
        "xdg-desktop-portal.service",
    ];
    if exists("systemctl") {
        let _ = run(
            "dbus-update-activation-environment",
            &[
                "--systemd",
                "WAYLAND_DISPLAY",
                "XDG_CURRENT_DESKTOP",
                "XDG_SESSION_TYPE",
                "XDG_DATA_DIRS",
                "WEATHER_UNITS",
            ],
        );
        run(
            "systemctl",
            &[
                "--user",
                "import-environment",
                "WAYLAND_DISPLAY",
                "XDG_CURRENT_DESKTOP",
                "XDG_SESSION_TYPE",
                "XDG_DATA_DIRS",
                "WEATHER_UNITS",
            ],
        )?;
        for unit in units {
            run("systemctl", &["--user", "restart", unit])?
        }
        return Ok(());
    }
    for name in [
        "xdg-desktop-portal-hyprland",
        "xdg-desktop-portal-gtk",
        "xdg-desktop-portal",
    ] {
        let _ = run("killall", &["-q", name]);
        if let Some(path) = [format!("/usr/lib/{name}"), format!("/usr/libexec/{name}")]
            .iter()
            .find(|p| Path::new(p).is_file())
        {
            launch(path, &[])?
        }
    }
    Ok(())
}

pub fn dropdown(args: &[String]) -> Result<()> {
    let _lock = lock("dropdown")?;
    let startup = args
        .iter()
        .any(|a| matches!(a.as_str(), "--startup" | "--init"));
    let mut argv = vec![];
    for arg in args
        .iter()
        .filter(|a| !matches!(a.as_str(), "--startup" | "--init" | "--debug" | "-d"))
    {
        argv.extend(words(arg)?)
    }
    if argv.is_empty() {
        argv.push(DEFAULT_TERMINAL.into());
    }
    let program = Path::new(&argv[0]).file_name().and_then(|s| s.to_str());
    let class = if program == Some(DEFAULT_TERMINAL) {
        argv.insert(1, format!("--class={DROPDOWN_CLASS}"));
        DROPDOWN_CLASS.to_owned()
    } else {
        Path::new(&argv[0])
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    let stamp = runtime()?.join("arch-dropdown-last");
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
    if !startup {
        if let Ok(last) = text(&stamp).trim().parse::<u128>()
            && now.saturating_sub(last) < 250
        {
            return Ok(());
        }
        save(&stamp, now.to_string())?
    }
    let stored = runtime()?.join("arch-dropdown-address");
    let mut clients = hypr(&["clients"])?;
    let old = text(&stored);
    let find = |list: &serde_json::Value| {
        array(list)
            .iter()
            .filter(|c| {
                strv(c, "class").eq_ignore_ascii_case(&class)
                    || strv(c, "initialClass").eq_ignore_ascii_case(&class)
            })
            .max_by_key(|c| strv(c, "address") == old.trim())
            .cloned()
    };
    let mut client = find(&clients);
    if client.is_none() {
        let before: std::collections::HashSet<_> = array(&clients)
            .iter()
            .map(|c| strv(c, "address").to_owned())
            .collect();
        launch(
            &argv[0],
            &argv[1..].iter().map(String::as_str).collect::<Vec<_>>(),
        )?;
        for _ in 0..30 {
            clients = hypr(&["clients"])?;
            client = array(&clients)
                .iter()
                .find(|c| {
                    !before.contains(strv(c, "address"))
                        && (strv(c, "class").eq_ignore_ascii_case(&class)
                            || strv(c, "initialClass").eq_ignore_ascii_case(&class))
                })
                .cloned();
            if client.is_some() {
                break;
            }
            sleep(100)
        }
    }
    let c = client.ok_or("Could not identify the dropdown terminal window")?;
    let address = strv(&c, "address");
    save(&stored, address)?;
    let window = lua(&format!("address:{address}"));
    let ws = super::compositor::workspace()?;
    let visible =
        c["workspace"]["id"] == ws["id"] && !strv(&c["workspace"], "name").starts_with("special:");
    if startup || visible {
        eval(&format!(
            "hl.dispatch(hl.dsp.window.move({{ window = {window}, workspace = 'special:scratchpad', follow = false }}))"
        ))?;
        return Ok(());
    }
    let monitors = hypr(&["monitors"])?;
    let mon = array(&monitors)
        .iter()
        .find(|m| m["focused"] == true)
        .ok_or("No focused monitor")?;
    let scale = mon["scale"].as_f64().filter(|s| *s > 0.).unwrap_or(1.);
    let mut width = mon["width"].as_f64().unwrap_or(1920.);
    let mut height = mon["height"].as_f64().unwrap_or(1080.);
    if mon["transform"].as_u64().unwrap_or(0) % 2 == 1 {
        std::mem::swap(&mut width, &mut height)
    }
    width /= scale;
    height /= scale;
    let w = (width * 0.65) as i64;
    let h = (height * 0.65) as i64;
    let x = mon["x"].as_i64().unwrap_or(0) + (width * 0.175) as i64;
    let y = mon["y"].as_i64().unwrap_or(0) + (height * 0.1) as i64;
    eval(&format!(
        "hl.dispatch(hl.dsp.window.float({{ window = {window}, action = 'on' }}))"
    ))?;
    eval(&format!(
        "hl.dispatch(hl.dsp.window.move({{ window = {window}, workspace = {}, follow = false }}))",
        ws["id"]
    ))?;
    eval(&format!(
        "hl.dispatch(hl.dsp.window.resize({{ window = {window}, x = {w}, y = {h}, exact = true }}))"
    ))?;
    eval(&format!(
        "hl.dispatch(hl.dsp.window.move({{ window = {window}, x = {x}, y = {y}, exact = true }}))"
    ))?;
    eval(&format!(
        "hl.dispatch(hl.dsp.focus({{ window = {window} }}))"
    ))
}
pub fn ghostty_guard(args: &[String]) -> Result<()> {
    let notify_changes = action(args, "silent", &["silent", "notify"])? == "notify";
    let config = config()?;
    let listed = output("ghostty", &["+list-themes"]).unwrap_or_default();
    let mut changed = false;
    for path in [
        config.join("hypr/user_configs/ghostty.conf"),
        config.join("ghostty/config"),
    ] {
        if !path.is_file() {
            continue;
        }
        let original = text(&path);
        let theme = original.lines().find_map(|l| {
            l.trim()
                .strip_prefix("theme")
                .and_then(|s| s.trim().strip_prefix('='))
                .map(|s| s.trim().trim_matches('"'))
        });
        if let Some(theme) = theme {
            let valid = theme.split(',').all(|t| {
                let t = t
                    .trim()
                    .trim_start_matches("light:")
                    .trim_start_matches("dark:");
                Path::new(t).is_absolute() && Path::new(t).is_file()
                    || config.join("ghostty/themes").join(t).is_file()
                    || env_path("GHOSTTY_RESOURCES_DIR")
                        .is_some_and(|p| p.join("themes").join(t).is_file())
                    || listed
                        .lines()
                        .any(|l| l.trim_end_matches(" (user)").trim_end_matches(" (builtin)") == t)
            });
            if !valid {
                let rewritten = original
                    .lines()
                    .map(|l| {
                        if l.trim_start().starts_with("theme") && l.contains('=')
                            || l.trim_start().starts_with("config-file")
                                && l.contains("wallust.conf")
                        {
                            format!("#{l}")
                        } else {
                            l.into()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
                    + "\n";
                save(path, rewritten)?;
                changed = true
            }
        }
    }
    if changed {
        let _ = run("pkill", &["-SIGUSR2", "-x", "ghostty"]);
        if notify_changes {
            notify(
                "Ghostty colors restored",
                "Configured theme was not installed",
            )
        }
    }
    Ok(())
}

pub fn restart_bar_detached() -> Result<()> {
    let exe = env::current_exe()?;
    let unit = format!("arch-waybar-refresh-{}", std::process::id());
    let cfg = format!("--setenv=XDG_CONFIG_HOME={}", config()?.display());
    if !status(
        "systemd-run",
        &[
            "--user",
            "--collect",
            "--quiet",
            "--no-block",
            "--property=KillMode=none",
            "--unit",
            &unit,
            &cfg,
            &exe.to_string_lossy(),
            "waybarstartup",
            "--restart",
        ],
    ) {
        background(&["waybarstartup", "--restart"])?;
    }
    Ok(())
}
