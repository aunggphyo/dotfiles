//! Workspace, input and window operations using structured Hyprland IPC.
use super::runtime::*;
use crate::common::{Result, fail};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
};
pub const LAYOUTS: [&str; 4] = ["dwindle", "master", "scrolling", "monocle"];
pub fn workspace() -> Result<Value> {
    request("j/activeworkspace").or_else(|_| hypr(&["activeworkspace"]))
}
pub fn layout() -> Result<String> {
    let ws = workspace()?;
    for key in ["tiledLayout", "tiled_layout", "layout"] {
        if LAYOUTS.contains(&strv(&ws, key)) {
            return Ok(strv(&ws, key).into());
        }
    }
    let opt = hypr(&["getoption", "general:layout"])?;
    Ok(if LAYOUTS.contains(&strv(&opt, "str")) {
        strv(&opt, "str")
    } else {
        "dwindle"
    }
    .into())
}
fn selector(ws: &Value) -> Result<String> {
    if let Some(id) = ws["id"].as_i64().filter(|n| *n > 0) {
        return Ok(id.to_string());
    }
    let name = strv(ws, "name");
    if name.is_empty() {
        return fail("No active workspace");
    };
    Ok(
        if name.starts_with("name:") || name.starts_with("special:") {
            name.into()
        } else {
            format!("name:{name}")
        },
    )
}
pub fn persist(args: &[String]) -> Result<()> {
    let mut values = BTreeMap::new();
    let mut it = args.iter();
    let mut quiet = false;
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--quiet" | "--no-notify" => quiet = true,
            "--layout" | "--workspace" | "--monitor" | "--file" | "--lua-file" => {
                values.insert(
                    flag.as_str(),
                    it.next().ok_or("Missing argument value")?.clone(),
                );
            }
            _ => return fail(format!("Unknown option: {flag}")),
        }
    }
    let ws = workspace()?;
    let workspace = values.get("--workspace").cloned().unwrap_or(selector(&ws)?);
    let monitor = values
        .get("--monitor")
        .cloned()
        .unwrap_or_else(|| strv(&ws, "monitor").into());
    let name = values.get("--layout").cloned().unwrap_or(layout()?);
    let path = values
        .get("--lua-file")
        .map(std::path::PathBuf::from)
        .unwrap_or(config()?.join("hypr/user_configs/workspaces.lua"));
    crate::desktop::main(&[
        "workspace-layout".into(),
        path.to_string_lossy().into(),
        workspace.clone(),
        monitor.clone(),
        name.clone(),
    ])?;
    let legacy = values
        .get("--file")
        .map(std::path::PathBuf::from)
        .unwrap_or(config()?.join("hypr/workspaces.conf"));
    if legacy.is_file() {
        let mut found = false;
        let mut lines = vec![];
        for line in text(&legacy).lines() {
            let (body, comment) = line.split_once('#').unwrap_or((line, ""));
            let parts = body
                .trim()
                .strip_prefix("workspace")
                .and_then(|s| s.trim().strip_prefix('='))
                .map(|s| s.split(',').map(str::trim).collect::<Vec<_>>());
            if let Some(parts) = parts
                && parts.first() == Some(&workspace.as_str())
                && parts.iter().any(|s| {
                    s.strip_prefix("monitor:")
                        .is_some_and(|s| s.trim() == monitor)
                })
            {
                if !found {
                    let extras = parts
                        .iter()
                        .skip(1)
                        .filter(|s| !s.starts_with("monitor:") && !s.starts_with("layout:"))
                        .copied()
                        .collect::<Vec<_>>()
                        .join(", ");
                    lines.push(format!(
                        "workspace = {workspace}, monitor:{monitor}, layout:{name}{}{}",
                        if extras.is_empty() {
                            String::new()
                        } else {
                            format!(", {extras}")
                        },
                        if comment.is_empty() {
                            String::new()
                        } else {
                            format!(" #{comment}")
                        }
                    ));
                    found = true
                }
                continue;
            }
            lines.push(line.into())
        }
        if !found {
            lines.push(format!(
                "workspace = {workspace}, monitor:{monitor}, layout:{name}"
            ))
        }
        save(legacy, lines.join("\n") + "\n")?
    }
    if !quiet {
        println!("Saved workspace layout: {workspace} @ {monitor} -> {name}")
    }
    Ok(())
}
pub fn set_layout(target: &str, quiet: bool) -> Result<()> {
    if !LAYOUTS.contains(&target) {
        return fail("Invalid workspace layout");
    }
    let ws = workspace()?;
    let monitor = strv(&ws, "monitor");
    if monitor.is_empty() {
        return fail("No active monitor");
    }
    eval(&format!(
        "hl.workspace_rule({{ workspace = {}, monitor = {}, layout = {} }})",
        lua(&selector(&ws)?),
        lua(monitor),
        lua(target)
    ))?;
    let mut applied = false;
    for _ in 0..15 {
        if layout()? == target {
            applied = true;
            break;
        }
        sleep(30)
    }
    if !applied {
        return fail("Workspace layout did not apply");
    }
    persist(&["--quiet".into(), "--layout".into(), target.into()])?;
    eval("hl.dispatch(hl.dsp.event(\"kool:layout\"))")?;
    if !quiet {
        notify("Workspace layout", target)
    }
    Ok(())
}
pub fn change_layout(args: &[String]) -> Result<()> {
    let quiet = args
        .iter()
        .any(|s| matches!(s.as_str(), "--quiet" | "--no-notify"));
    let args: Vec<_> = args
        .iter()
        .filter(|s| !matches!(s.as_str(), "--quiet" | "--no-notify"))
        .cloned()
        .collect();
    let a = action(
        &args,
        "toggle",
        &[
            "init",
            "current",
            "status",
            "get",
            "toggle",
            "next",
            "master",
            "dwindle",
            "scrolling",
            "monocle",
        ],
    )?;
    if a == "init" {
        return Ok(());
    }
    let current = layout()?;
    if matches!(a, "current" | "status" | "get") {
        println!("{current}");
        return Ok(());
    }
    let order = ["master", "dwindle", "scrolling", "monocle"];
    let target = if matches!(a, "toggle" | "next") {
        order[(order.iter().position(|s| *s == current).unwrap_or(0) + 1) % 4]
    } else {
        a
    };
    set_layout(target, quiet)
}
pub fn layout_module(args: &[String]) -> Result<()> {
    let a = action(
        args,
        "status",
        &[
            "status",
            "menu",
            "next",
            "toggle",
            "master",
            "dwindle",
            "scrolling",
            "monocle",
        ],
    )?;
    if a == "status" {
        let current = layout()?;
        let icon = match current.as_str() {
            "master" => "ⓜ",
            "scrolling" => "🅂",
            "monocle" => "🄼",
            _ => "🄳",
        };
        println!(
            "{}",
            json!({"text":icon,"class":current,"tooltip":format!("Workspace layout: {current}\nLeft click: select · Right click: cycle")})
        );
        return Ok(());
    }
    if a == "menu" {
        if let Some(i) = menu(
            "Workspace layout",
            &LAYOUTS.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            "config-layout.rasi",
        )? {
            set_layout(LAYOUTS[i], false)?
        }
        return Ok(());
    }
    change_layout(&[a.into()])
}
pub fn keyboard(args: &[String]) -> Result<()> {
    let a = action(args, "status", &["status", "switch"])?;
    let devices = hypr(&["devices"])?;
    let keyboards: Vec<_> = array(&devices["keyboards"])
        .iter()
        .filter(|d| {
            !strv(d, "name").contains("avrcp") && !strv(d, "name").contains("Bluetooth Speaker")
        })
        .collect();
    let first = keyboards.first().ok_or("No keyboard was detected")?;
    let layouts: Vec<_> = strv(first, "layout").split(',').collect();
    let i = first["active_layout_index"].as_u64().unwrap_or(0) as usize % layouts.len();
    if a == "status" {
        println!("{}", layouts[i]);
        return Ok(());
    }
    for k in keyboards {
        hypr_command(&[
            "switchxkblayout",
            strv(k, "name"),
            &((i + 1) % layouts.len()).to_string(),
        ])?
    }
    notify("Keyboard layout", layouts[(i + 1) % layouts.len()]);
    Ok(())
}
const FCITX: &str = "org.fcitx.Fcitx5";
const CONTROLLER: &str = "org.fcitx.Fcitx.Controller1";

fn language_json(bus: &gio::DBusConnection) -> Value {
    let info = crate::bus::call(
        bus,
        FCITX,
        "/controller",
        CONTROLLER,
        "CurrentInputMethodInfo",
        None,
    )
    .ok()
    .and_then(|reply| reply.child_value(0).get::<String>())
    .unwrap_or_default();
    let (class, tip) = if info == "keyboard-mm" {
        ("mm", "Myanmar · Click to switch language")
    } else if info == "keyboard-us" {
        ("en", "English (US) · Click to switch language")
    } else {
        ("unknown", "Input method unavailable")
    };
    json!({"text":"\u{200b}","class":class,"tooltip":tip})
}
pub fn language(args: &[String]) -> Result<()> {
    if args.is_empty() {
        let state = crate::bus::connect(gio::BusType::Session).map(|bus| language_json(&bus)).unwrap_or_else(|_| json!({"text":"\u{200b}","class":"unknown","tooltip":"Input method unavailable"}));
        println!("{state}");
        return Ok(());
    }
    let bus = crate::bus::connect(gio::BusType::Session)?;
    if args == ["--toggle"] {
        crate::bus::call(&bus, FCITX, "/controller", CONTROLLER, "Toggle", None)?;
        return Ok(());
    }
    if args != ["--watch"] {
        return fail("Usage: arch fcitxlanguage [--watch | --toggle]");
    }
    // Fcitx's controller does not signal all external input method switches.
    let mut previous = Value::Null;
    loop {
        let state = language_json(&bus);
        if state != previous {
            println!("{state}");
            previous = state;
        }
        sleep(1000);
    }
}
pub fn watch(args: &[String]) -> Result<()> {
    let a = action(args, "layout", &["layout", "keyboard"])?;
    let render = || {
        if a == "layout" {
            layout_module(&[])
        } else {
            language(&[])
        }
    };
    render()?;
    events(|event| {
        if [
            "workspace",
            "focusedmon",
            "configreloaded",
            "activelayout",
            "custom>>kool:layout",
        ]
        .iter()
        .any(|s| event.starts_with(s))
        {
            render()?
        }
        Ok(())
    })
}
pub fn float_all() -> Result<()> {
    let ws = workspace()?;
    let clients = hypr(&["clients"])?;
    for c in array(&clients) {
        if c["workspace"]["id"] == ws["id"] {
            eval(&format!(
                "hl.dispatch(hl.dsp.window.float({{ window = {}, action = 'toggle' }}))",
                lua(&format!("address:{}", strv(c, "address")))
            ))?
        }
    }
    Ok(())
}
pub fn active_audio() -> Result<()> {
    let window = hypr(&["activewindow"])?;
    let pid = window["pid"]
        .as_u64()
        .filter(|n| *n > 1)
        .ok_or("No active window PID")?;
    let mut pids = HashSet::new();
    let mut queue = vec![pid];
    while let Some(pid) = queue.pop() {
        if !pids.insert(pid) {
            continue;
        }
        if let Ok(children) = output("pgrep", &["-P", &pid.to_string()]) {
            queue.extend(
                children
                    .split_whitespace()
                    .filter_map(|s| s.parse::<u64>().ok()),
            )
        }
    }
    let inputs: Value =
        serde_json::from_str(&output("pactl", &["-f", "json", "list", "sink-inputs"])?)?;
    let normalize = |s: &str| {
        s.to_lowercase()
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { ' ' })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let class = normalize(strv(&window, "class"));
    let title = normalize(strv(&window, "title"));
    let matched: Vec<_> = array(&inputs)
        .iter()
        .filter(|i| {
            let p = &i["properties"];
            pids.contains(
                &p["application.process.id"]
                    .as_str()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0),
            ) || (!class.is_empty()
                && [
                    "application.name",
                    "application.id",
                    "application.process.binary",
                ]
                .iter()
                .any(|k| normalize(strv(p, k)).contains(&class)))
                || (!title.is_empty() && normalize(strv(p, "media.name")).contains(&title))
        })
        .collect();
    if matched.is_empty() {
        return fail("No audio stream for the active window");
    }
    let mute = !matched.iter().all(|i| i["mute"] == true);
    for input in matched {
        run(
            "pactl",
            &[
                "set-sink-input-mute",
                &input["index"].to_string(),
                if mute { "yes" } else { "no" },
            ],
        )?
    }
    notify("Application audio", if mute { "Muted" } else { "Unmuted" });
    Ok(())
}
pub fn per_window(args: &[String]) -> Result<()> {
    let a = action(args, "toggle", &["toggle", "status", "listener"])?;
    if a == "listener" {
        fs::create_dir_all(runtime()?)?;
        let file = fs::File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(runtime()?.join("arch-window-keyboard.lock"))?;
        if file.try_lock().is_err() {
            return Ok(());
        }
        return events(|line| {
            if line.starts_with("activewindow") {
                restore_window(false)?
            }
            Ok(())
        });
    }
    if a == "status" {
        let map = window_map()?;
        let ws = hypr(&["activewindow"])?;
        println!(
            "{}",
            map.get(strv(&ws, "address"))
                .map(String::as_str)
                .unwrap_or("us")
        );
        return Ok(());
    }
    let _ = background(&["tak0-per-window-switch", "--listener"]);
    restore_window(true)
}
fn window_map() -> Result<BTreeMap<String, String>> {
    Ok(text(cache()?.join("kb_layout_per_window"))
        .lines()
        .filter_map(|l| l.split_once(':'))
        .map(|(a, b)| (a.into(), b.into()))
        .collect())
}
fn restore_window(toggle: bool) -> Result<()> {
    let _lock = lock("window-keyboard-map")?;
    let mut map = window_map()?;
    let ws = hypr(&["activewindow"])?;
    let address = strv(&ws, "address");
    if address.is_empty() {
        return Ok(());
    }
    let devices = hypr(&["devices"])?;
    let first = array(&devices["keyboards"]).first().ok_or("No keyboard")?;
    let layouts: Vec<_> = strv(first, "layout").split(',').collect();
    let current = map.get(address).map(String::as_str).unwrap_or(layouts[0]);
    let i = (layouts.iter().position(|s| *s == current).unwrap_or(0) + usize::from(toggle))
        % layouts.len();
    for keyboard in array(&devices["keyboards"]) {
        hypr_command(&["switchxkblayout", strv(keyboard, "name"), &i.to_string()])?
    }
    if toggle {
        map.insert(address.into(), layouts[i].into());
        save(
            cache()?.join("kb_layout_per_window"),
            map.iter()
                .map(|(k, v)| format!("{k}:{v}\n"))
                .collect::<String>(),
        )?
    }
    Ok(())
}
