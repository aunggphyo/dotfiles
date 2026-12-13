//! Native display store, validation, geometry and application controller.
//! Device identity follows make/model/serial, independently of connector names.
mod scale;
use super::runtime::*;
use crate::common::{Result, fail, read_json};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};
fn one() -> f64 {
    1.
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Monitor {
    pub identity: String,
    pub port: String,
    pub enabled: bool,
    pub mode: String,
    #[serde(default = "one")]
    pub scale: f64,
    #[serde(default)]
    pub transform: u32,
    #[serde(default)]
    pub x: i64,
    #[serde(default)]
    pub y: i64,
    #[serde(default)]
    pub grid: Value,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Layout {
    pub monitors: Vec<Monitor>,
    #[serde(default)]
    pub primary: String,
    #[serde(default)]
    pub waybar: Value,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
#[derive(Clone, Serialize, Deserialize, Default)]
struct Set {
    #[serde(default)]
    label: String,
    #[serde(default)]
    default: String,
    #[serde(default)]
    layouts: BTreeMap<String, Layout>,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Store {
    version: u32,
    #[serde(default)]
    fingerprints: BTreeMap<String, Set>,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}
impl Default for Store {
    fn default() -> Self {
        Self {
            version: 1,
            fingerprints: BTreeMap::new(),
            extra: BTreeMap::new(),
        }
    }
}
fn store_path() -> Result<PathBuf> {
    Ok(env_path("DP_STORE_FILE")
        .unwrap_or(config()?.join("hypr/user_configs/display-layouts.json")))
}
fn state_dir() -> Result<PathBuf> {
    Ok(env_path("DP_RUNTIME_DIR")
        .unwrap_or(runtime()?)
        .join("kooldots-display-profiles"))
}
fn monitor_lua_path() -> Result<PathBuf> {
    Ok(env_path("DP_MONITORS_LUA").unwrap_or(config()?.join("hypr/user_configs/monitors.lua")))
}
fn store() -> Result<Store> {
    let path = store_path()?;
    if !path.exists() {
        return Ok(Store::default());
    }
    let store: Store = read_json(&path)
        .map_err(|e| format!("Cannot read display layouts; nothing was overwritten: {e}"))?;
    if store.version != 1 {
        return fail("Display store belongs to another version; refusing to modify it");
    };
    Ok(store)
}
fn write_store(store: &Store) -> Result<()> {
    save(store_path()?, serde_json::to_vec_pretty(store)?)
}
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b' ' | b'.' | b'-' | b'_'))
}
pub fn mode_dimensions(mode: &str) -> Result<(u32, u32, f64)> {
    let (size, rr) = mode
        .trim_end_matches("Hz")
        .split_once('@')
        .ok_or("Mode needs WIDTHxHEIGHT@REFRESH")?;
    let (w, h) = size.split_once('x').ok_or("Invalid monitor resolution")?;
    let (w, h, rr) = (w.parse::<u32>()?, h.parse::<u32>()?, rr.parse::<f64>()?);
    if w == 0 || h == 0 || !rr.is_finite() || rr <= 0. {
        return fail("Invalid monitor resolution or refresh rate");
    };
    Ok((w, h, rr))
}
pub fn validate(layout: &Layout) -> Result<()> {
    if layout.monitors.is_empty() || !layout.monitors.iter().any(|m| m.enabled) {
        return fail("A layout must enable at least one monitor");
    };
    let mut ports = HashSet::new();
    for m in &layout.monitors {
        if m.identity.is_empty() || m.port.is_empty() || !ports.insert(&m.port) {
            return fail("Missing or duplicate monitor identity/port");
        };
        if !m.scale.is_finite() || m.scale <= 0. || m.transform > 7 {
            return fail("Invalid monitor scale or transform");
        };
        if m.enabled {
            mode_dimensions(&m.mode)?;
        }
    }
    let mode = layout.waybar["mode"].as_str().unwrap_or("all");
    if !["all", "primary", "selected"].contains(&mode) {
        return fail("Invalid Waybar output mode");
    };
    Ok(())
}
fn identity(m: &Value) -> String {
    if strv(m, "make").is_empty() && strv(m, "model").is_empty() {
        strv(m, "name").into()
    } else {
        format!(
            "{}|{}|{}",
            strv(m, "make"),
            strv(m, "model"),
            strv(m, "serial")
        )
    }
}
fn fingerprint(monitors: &[Value]) -> String {
    let mut ids = monitors.iter().map(identity).collect::<Vec<_>>();
    ids.sort();
    ids.join(" + ")
}
fn monitors() -> Result<Vec<Value>> {
    let data = hypr(&["monitors", "all"])?;
    let mut monitors = array(&data).to_vec();
    monitors.sort_by(|a, b| strv(a, "name").cmp(strv(b, "name")));
    Ok(monitors)
}
fn best_mode(m: &Value) -> Result<String> {
    let w = m["width"].as_u64().unwrap_or(0);
    let h = m["height"].as_u64().unwrap_or(0);
    let rr = m["refreshRate"].as_f64().unwrap_or(60.);
    let modes = array(&m["availableModes"])
        .iter()
        .filter_map(Value::as_str)
        .map(|s| s.trim_end_matches("Hz").to_owned())
        .filter(|s| mode_dimensions(s).is_ok())
        .collect::<Vec<_>>();
    if w > 0 && h > 0 {
        if let Some(mode) = modes
            .iter()
            .filter(|s| s.starts_with(&format!("{w}x{h}@")))
            .min_by(|a, b| {
                let da = (mode_dimensions(a).unwrap().2 - rr).abs();
                let db = (mode_dimensions(b).unwrap().2 - rr).abs();
                da.total_cmp(&db)
            })
        {
            return Ok(mode.clone());
        }
        return Ok(format!("{w}x{h}@{rr:.2}"));
    }
    modes
        .into_iter()
        .max_by(|a, b| {
            let (aw, ah, ar) = mode_dimensions(a).unwrap();
            let (bw, bh, br) = mode_dimensions(b).unwrap();
            (u64::from(aw) * u64::from(ah))
                .cmp(&(u64::from(bw) * u64::from(bh)))
                .then(ar.total_cmp(&br))
        })
        .ok_or_else(|| "Monitor reports neither an available mode nor a live resolution".into())
}
fn capture(live: &[Value]) -> Result<Layout> {
    let mut monitors = vec![];
    for (i, m) in live.iter().enumerate() {
        monitors.push(Monitor {
            identity: identity(m),
            port: strv(m, "name").into(),
            enabled: m["disabled"] != true,
            mode: best_mode(m)?,
            scale: m["scale"].as_f64().unwrap_or(1.),
            transform: m["transform"].as_u64().unwrap_or(0) as u32,
            x: m["x"].as_i64().unwrap_or(0),
            y: m["y"].as_i64().unwrap_or(0),
            grid: json!({"row":1,"order":i+1,"valign":"top"}),
            extra: BTreeMap::new(),
        })
    }
    let primary = live
        .iter()
        .find(|m| m["focused"] == true)
        .or(live.first())
        .map(identity)
        .unwrap_or_default();
    Ok(Layout {
        monitors,
        primary,
        waybar: json!({"mode":"all","outputs":[]}),
        extra: BTreeMap::new(),
    })
}
fn assign_ports(layout: &Layout, live: &[Value]) -> Layout {
    let mut result = layout.clone();
    let mut used = HashSet::new();
    result.monitors.retain_mut(|m| {
        let mut candidates = live
            .iter()
            .filter(|v| identity(v) == m.identity && !used.contains(strv(v, "name")))
            .collect::<Vec<_>>();
        candidates.sort_by(|a, b| strv(a, "name").cmp(strv(b, "name")));
        let Some(matched) = candidates
            .iter()
            .find(|v| strv(v, "name") == m.port)
            .copied()
            .or(candidates.first().copied())
        else {
            return false;
        };
        m.port = strv(matched, "name").into();
        used.insert(m.port.clone());
        true
    });
    result
}
fn generated(live: &[Value], store: &Store) -> Result<Layout> {
    let mut layout = capture(live)?;
    for m in &mut layout.monitors {
        m.enabled = true;
        m.scale = 1.;
        m.transform = 0;
        let mut sets = store.fingerprints.iter().collect::<Vec<_>>();
        sets.sort_by_key(|(k, _)| (std::cmp::Reverse(k.split(" + ").count()), *k));
        let mut found = false;
        for (_, set) in sets {
            let names = std::iter::once(&set.default).chain(set.layouts.keys());
            for name in names {
                if let Some(other) = set
                    .layouts
                    .get(name)
                    .and_then(|l| l.monitors.iter().find(|v| v.identity == m.identity))
                {
                    m.scale = other.scale;
                    m.transform = other.transform;
                    found = true;
                    break;
                }
            }
            if found {
                break;
            }
        }
    }
    grid(&mut layout)?;
    Ok(layout)
}
pub fn grid(layout: &mut Layout) -> Result<()> {
    let mut rows = BTreeMap::<i64, Vec<usize>>::new();
    for (i, m) in layout
        .monitors
        .iter()
        .enumerate()
        .filter(|(_, m)| m.enabled)
    {
        rows.entry(m.grid["row"].as_i64().unwrap_or(1))
            .or_default()
            .push(i)
    }
    let mut y: f64 = 0.;
    for indexes in rows.values_mut() {
        indexes.sort_by_key(|i| {
            layout.monitors[*i].grid["order"]
                .as_i64()
                .unwrap_or(*i as i64)
        });
        let size = |m: &Monitor| -> Result<(f64, f64)> {
            let (w, h, _) = mode_dimensions(&m.mode)?;
            let (w, h) = if m.transform % 2 == 1 { (h, w) } else { (w, h) };
            Ok((f64::from(w) / m.scale, f64::from(h) / m.scale))
        };
        let height = indexes
            .iter()
            .map(|i| size(&layout.monitors[*i]).map(|(_, h)| h))
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .fold(0., f64::max);
        let mut x: f64 = 0.;
        for i in indexes {
            let m = &mut layout.monitors[*i];
            let (w, h) = size(m)?;
            m.x = x.round() as i64;
            m.y = (y + match m.grid["valign"].as_str() {
                Some("bottom") => height - h,
                Some("center") => (height - h) / 2.,
                _ => 0.,
            })
            .round() as i64;
            x += w;
        }
        y += height;
    }
    Ok(())
}
fn code(m: &Monitor) -> String {
    if !m.enabled {
        return format!(
            "hl.monitor({{ output = {}, disabled = true }})",
            lua(&m.port)
        );
    }
    format!(
        "hl.monitor({{ output = {}, mode = {}, position = {}, scale = {}, transform = {}, disabled = false }})",
        lua(&m.port),
        lua(&m.mode),
        lua(&format!("{}x{}", m.x, m.y)),
        m.scale,
        m.transform
    )
}
fn manual_rules() -> Result<bool> {
    let contents = text(monitor_lua_path()?);
    let active = contents
        .lines()
        .filter(|l| !l.trim_start().starts_with("--"))
        .collect::<Vec<_>>()
        .join("\n");
    Ok(!contents.contains("Generated by arch displayprofile")
        && !contents.contains("Generated by displayprofile.sh")
        && regex_lite::Regex::new(r"hl\.monitor\s*[({]")?.is_match(&active))
}
fn lid_closed() -> bool {
    match env::var("DP_LID_STATE").as_deref() {
        Ok("closed") => return true,
        Ok("open") => return false,
        _ => {}
    }
    if let Ok(entries) = fs::read_dir("/proc/acpi/button/lid") {
        return entries
            .filter_map(|e| e.ok())
            .any(|e| text(e.path().join("state")).contains("closed"));
    }
    false
}
fn overridden(layout: &Layout) -> Layout {
    let mut layout = layout.clone();
    let internal = |m: &Monitor| ["eDP", "LVDS", "DSI"].iter().any(|p| m.port.starts_with(p));
    if lid_closed() && layout.monitors.iter().any(|m| m.enabled && !internal(m)) {
        for m in &mut layout.monitors {
            if internal(m) {
                m.enabled = false
            }
        }
    }
    layout
}
fn verified(m: &Monitor, live: &[Value]) -> bool {
    let Ok((w, h, rr)) = mode_dimensions(&m.mode) else {
        return false;
    };
    live.iter().any(|v| {
        let width = v["width"].as_u64().unwrap_or(0);
        let height = v["height"].as_u64().unwrap_or(0);
        strv(v, "name") == m.port
            && v["disabled"] != true
            && v["transform"].as_u64().unwrap_or(0) == u64::from(m.transform)
            && ((width == u64::from(w) && height == u64::from(h))
                || (m.transform % 2 == 1 && width == u64::from(h) && height == u64::from(w)))
            && v["x"].as_i64() == Some(m.x)
            && v["y"].as_i64() == Some(m.y)
            && (v["scale"].as_f64().unwrap_or(1.) - m.scale).abs() < 0.01
            && (v["refreshRate"].as_f64().unwrap_or(0.) - rr).abs() < 0.5
    })
}
fn apply(layout: &Layout, fp: &str, name: &str, persist: bool, dry: bool) -> Result<()> {
    validate(layout)?;
    let runtime = overridden(layout);
    validate(&runtime)?;
    if dry {
        for m in runtime.monitors.iter().filter(|m| m.enabled) {
            println!("Enable and verify: {}", code(m))
        }
        for m in runtime.monitors.iter().filter(|m| !m.enabled) {
            println!("Disable after verification: {}", code(m))
        }
        return Ok(());
    }
    for m in runtime.monitors.iter().filter(|m| m.enabled) {
        eval(&code(m))?
    }
    let attempts = env::var("DP_VERIFY_ATTEMPTS")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(10)
        .clamp(1, 100);
    let mut good = false;
    for _ in 0..attempts {
        let live = monitors()?;
        if runtime
            .monitors
            .iter()
            .filter(|m| m.enabled)
            .all(|m| verified(m, &live))
        {
            good = true;
            break;
        }
        sleep(100)
    }
    if !good {
        return fail("An enabled monitor did not apply; no outputs were disabled");
    }
    for m in runtime.monitors.iter().filter(|m| !m.enabled) {
        eval(&code(m))?
    }
    if !monitors()?.iter().any(|m| m["disabled"] != true) {
        let rescue = generated(&monitors()?, &Store::default())?;
        for m in rescue.monitors {
            let _ = eval(&code(&m));
        }
        return fail("No active outputs remained; attempted to restore connected monitors");
    }
    if let Some(m) = runtime
        .monitors
        .iter()
        .find(|m| m.enabled && m.identity == runtime.primary)
    {
        let _ = eval(&format!(
            "hl.dispatch(hl.dsp.focus({{ monitor = {} }}))",
            lua(&m.port)
        ));
    }
    if persist && !manual_rules()? {
        let contents = format!(
            "-- Generated by arch displayprofile; do not edit by hand.\n-- Monitor set: {fp}\n-- Layout: {name}\n{}\n",
            layout
                .monitors
                .iter()
                .map(code)
                .collect::<Vec<_>>()
                .join("\n")
        );
        save(monitor_lua_path()?, contents)?
    }
    let dir = state_dir()?;
    save(
        dir.join("active-layout.json"),
        serde_json::to_vec_pretty(layout)?,
    )?;
    save(dir.join("active-layout.fingerprint"), format!("{fp}\n"))?;
    save(dir.join("current"), format!("{fp}\n{name}\n"))?;
    let previous = text(dir.join("waybar-config"));
    let cfg = generate_waybar(&runtime)?;
    if previous.trim() != cfg.to_string_lossy() {
        save(dir.join("waybar-config"), cfg.to_string_lossy().as_bytes())?;
        let _ = background(&["waybarstartup", "--restart"]);
    }
    Ok(())
}
fn generate_waybar(layout: &Layout) -> Result<PathBuf> {
    let base = env_path("DP_WAYBAR_CONFIG").unwrap_or(config()?.join("waybar/config"));
    let mode = layout.waybar["mode"].as_str().unwrap_or("all");
    if mode == "all" {
        return Ok(base);
    }
    let ports = layout
        .monitors
        .iter()
        .filter(|m| {
            m.enabled
                && (mode == "primary" && m.identity == layout.primary
                    || mode == "selected"
                        && array(&layout.waybar["outputs"])
                            .iter()
                            .any(|v| v.as_str() == Some(&m.identity)))
        })
        .map(|m| m.port.clone())
        .collect::<Vec<_>>();
    if ports.is_empty() {
        return fail("Waybar selection has no enabled outputs");
    };
    let mut data = crate::snapshot::jsonc(&fs::read_to_string(&base)?)?;
    if let Some(bars) = data.as_array_mut() {
        for bar in bars {
            bar["output"] = json!(ports)
        }
    } else {
        data["output"] = json!(ports)
    }
    let path = state_dir()?.join("config-active");
    save(&path, serde_json::to_vec_pretty(&data)?)?;
    Ok(path)
}
pub fn waybar_config() -> Result<PathBuf> {
    let path = text(state_dir()?.join("waybar-config"));
    let p = PathBuf::from(path.trim());
    let config = config()?;
    let default = config.join("waybar/config");
    let override_path = env_path("DP_WAYBAR_CONFIG");
    let old_default = p == config.join("hypr/waybar/config")
        && default.is_file()
        && override_path.as_deref() != Some(p.as_path());
    Ok(if p.is_file() && !old_default {
        p
    } else {
        override_path.unwrap_or(default)
    })
}
pub fn config_newer() -> Result<bool> {
    let dir = state_dir()?;
    let stamp = fs::metadata(dir.join("current"))
        .and_then(|m| m.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH);
    for path in [
        monitor_lua_path()?,
        config()?.join("hypr/lua/monitors.lua"),
        config()?.join("hypr/user_configs/user_laptops.lua"),
    ] {
        if fs::metadata(path)
            .and_then(|m| m.modified())
            .is_ok_and(|t| t > stamp)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn controller(args: &[String]) -> Result<()> {
    let mut dry = false;
    let mut args = args
        .iter()
        .filter(|a| {
            if a.as_str() == "--dry-run" {
                dry = true;
                false
            } else {
                true
            }
        })
        .cloned()
        .collect::<Vec<_>>();
    if args.is_empty() {
        args.push("auto".into())
    }
    let explicit = args[0] == "--";
    let verb = if explicit {
        "layout"
    } else {
        args[0].trim_start_matches("--")
    };
    let name = args
        .get(if explicit {
            1
        } else if args.get(1).is_some_and(|s| s == "--") {
            2
        } else {
            1
        })
        .map(String::as_str)
        .unwrap_or("");
    if verb == "waybar-config" {
        println!("{}", waybar_config()?.display());
        return Ok(());
    }
    if verb == "config-newer" {
        if config_newer()? {
            return Ok(());
        }
        return fail("Monitor configuration has not changed");
    }
    let _lock = if dry {
        None
    } else {
        Some(lock("display-profile")?)
    };
    let live = monitors()?;
    if live.is_empty() {
        return Ok(());
    }
    let fp = fingerprint(&live);
    let mut data = store()?;
    match verb {
        "list" => {
            if let Some(set) = data.fingerprints.get(&fp) {
                for name in set.layouts.keys() {
                    println!("{name}")
                }
            }
        }
        "monitors-json" => {
            let path = state_dir()?.join("monitors.json");
            if dry {
                println!("{}", serde_json::to_string_pretty(&live)?)
            } else {
                save(&path, serde_json::to_vec_pretty(&live)?)?;
                println!("{}", path.display())
            }
        }
        "capture" | "set-default" | "delete" | "label" => {
            if !valid_name(name) {
                return fail(
                    "Layout names must be 1–32 characters: letters, digits, spaces, dot, dash or underscore",
                );
            };
            let set = data.fingerprints.entry(fp.clone()).or_default();
            match verb {
                "capture" => {
                    let layout = capture(&live)?;
                    validate(&layout)?;
                    set.layouts.insert(name.into(), layout);
                    if set.default.is_empty() {
                        set.default = name.into()
                    }
                }
                "set-default" => {
                    if !set.layouts.contains_key(name) {
                        return fail("No such layout");
                    };
                    set.default = name.into()
                }
                "delete" => {
                    set.layouts.remove(name);
                    if set.default == name {
                        set.default = set.layouts.keys().next().cloned().unwrap_or_default()
                    }
                }
                _ => set.label = name.into(),
            };
            if !dry {
                write_store(&data)?
            } else {
                println!("Would {verb} {name}")
            }
        }
        "auto" | "reapply" => {
            let saved = data.fingerprints.get(&fp);
            if saved.is_none_or(|s| s.layouts.is_empty()) && manual_rules()? {
                return Ok(());
            }
            let reapplied = if verb == "reapply"
                && text(state_dir()?.join("active-layout.fingerprint")).trim() == fp
            {
                read_json::<Layout>(&state_dir()?.join("active-layout.json")).ok()
            } else {
                None
            };
            let (name, layout) = match reapplied {
                Some(layout) => ("(auto)".into(), layout),
                None => automatic_layout(&live, &data, saved)?,
            };
            apply(&layout, &fp, &name, false, dry)?;
        }
        "import-nwg" => {
            if name.is_empty() {
                return fail("import-nwg requires a file");
            };
            let layout = from_nwg(&fs::read_to_string(name)?, &live)?;
            apply(&layout, &fp, "(auto)", true, dry)?;
        }
        _ => {
            let name = if explicit || verb == "layout" {
                name
            } else {
                args[0].as_str()
            };
            let layout = data
                .fingerprints
                .get(&fp)
                .and_then(|s| s.layouts.get(name))
                .ok_or("No saved layout by that name for this monitor set")?;
            apply(&assign_ports(layout, &live), &fp, name, true, dry)?;
        }
    }
    Ok(())
}
pub fn from_nwg(text: &str, live: &[Value]) -> Result<Layout> {
    let mut layout = capture(live)?;
    let re = regex_lite::Regex::new(
        r"^(.+),([1-9][0-9]*x[1-9][0-9]*@[0-9.]+),(-?[0-9]+)x(-?[0-9]+),([0-9.]+)$",
    )?;
    for line in text.lines() {
        let Some(value) = line.trim().strip_prefix("monitor=") else {
            continue;
        };
        let (name, change) = if let Some(name) = value.strip_suffix(",disable") {
            (name, None)
        } else if let Some((name, transform)) = value.rsplit_once(",transform,") {
            let m = layout
                .monitors
                .iter_mut()
                .find(|m| {
                    m.port == name
                        || live.iter().any(|v| {
                            identity(v) == m.identity
                                && format!("desc:{}", strv(v, "description"))
                                    == name.replace("##", "#")
                        })
                })
                .ok_or("Unknown monitor in imported transform")?;
            m.transform = transform.parse()?;
            continue;
        } else if let Some(c) = re.captures(value) {
            let name = c[1].to_owned();
            let change = (
                c[2].to_owned(),
                c[3].parse::<i64>()?,
                c[4].parse::<i64>()?,
                c[5].parse::<f64>()?,
            );
            let m = layout
                .monitors
                .iter_mut()
                .find(|m| {
                    m.port == name
                        || live.iter().any(|v| {
                            identity(v) == m.identity
                                && format!("desc:{}", strv(v, "description"))
                                    == name.replace("##", "#")
                        })
                })
                .ok_or("Unknown monitor in imported layout")?;
            m.enabled = true;
            m.mode = change.0;
            m.x = change.1;
            m.y = change.2;
            m.scale = change.3;
            continue;
        } else {
            return fail(
                "Unsupported nwg monitor line; mirrored/color-managed outputs must be configured manually",
            );
        };
        let m = layout
            .monitors
            .iter_mut()
            .find(|m| m.port == name)
            .ok_or("Unknown disabled monitor")?;
        let _: Option<()> = change;
        m.enabled = false;
    }
    validate(&layout)?;
    Ok(layout)
}

fn automatic_layout(live: &[Value], data: &Store, saved: Option<&Set>) -> Result<(String, Layout)> {
    if let Some(set) = saved
        && let Some((name, layout)) = set
            .layouts
            .get_key_value(&set.default)
            .or_else(|| set.layouts.first_key_value())
    {
        return Ok((name.clone(), assign_ports(layout, live)));
    }
    Ok(("(auto)".into(), generated(live, data)?))
}

fn represents_live(layout: &Layout, live: &[Value]) -> bool {
    live.iter().all(|output| {
        let configured = layout
            .monitors
            .iter()
            .find(|monitor| monitor.port == strv(output, "name"));
        if output["disabled"] == true {
            configured.is_none_or(|monitor| !monitor.enabled)
        } else {
            let mirror = strv(output, "mirrorOf");
            (mirror.is_empty() || mirror == "none")
                && configured.is_some_and(|monitor| {
                    monitor.enabled && verified(monitor, std::slice::from_ref(output))
                })
        }
    })
}

fn layout_row(name: &str, layout: &Layout) -> super::spotlight::Row {
    let displays = layout
        .monitors
        .iter()
        .filter(|monitor| monitor.enabled)
        .collect::<Vec<_>>();
    let screens = displays
        .iter()
        .filter_map(|monitor| {
            let (width, height, _) = mode_dimensions(&monitor.mode).ok()?;
            let (width, height) = if monitor.transform % 2 == 1 {
                (height, width)
            } else {
                (width, height)
            };
            Some([
                monitor.x as f64,
                monitor.y as f64,
                f64::from(width) / monitor.scale,
                f64::from(height) / monitor.scale,
            ])
        })
        .collect();
    let ports = displays
        .iter()
        .map(|monitor| monitor.port.as_str())
        .collect::<Vec<_>>();
    super::spotlight::Row {
        label: name.into(),
        screens,
        detail: ports.join(" · "),
        ..Default::default()
    }
}

pub fn menu_main() -> Result<()> {
    use super::spotlight::{self, Row};

    let actions = [
        ("Automatic", "monitor"),
        ("Arrange monitors", "monitor"),
        ("Save current state as…", "download"),
        ("Edit parameters", "settings"),
        ("Set default…", "circle-dot"),
        ("Rename monitor set…", "file-input"),
        ("Delete layout…", "trash"),
        ("Reset layout store…", "rotate-cw"),
    ];
    let mut names = Vec::new();
    let Some(row) = spotlight::pick("monitors", || {
        let live = monitors()?;
        let fp = fingerprint(&live);
        let data = store()?;
        let saved = data.fingerprints.get(&fp);
        let mut rows = Vec::new();
        let current = text(state_dir()?.join("current"));
        let current = current
            .lines()
            .next()
            .filter(|value| *value == fp)
            .and_then(|_| current.lines().nth(1));
        if let Some(set) = saved {
            names = set.layouts.keys().cloned().collect();
            for (name, layout) in &set.layouts {
                let layout = assign_ports(layout, &live);
                if layout.monitors.len() != live.len() || validate(&layout).is_err() {
                    continue;
                }
                let layout = overridden(&layout);
                let mut row = layout_row(name, &layout);
                row.active = represents_live(&layout, &live);
                row.value = name.clone();
                rows.push(row);
            }
        }
        // Prefer the last applied name when multiple profiles share geometry.
        let active_profile = rows
            .iter()
            .position(|row| row.active && Some(row.value.as_str()) == current)
            .or_else(|| rows.iter().position(|row| row.active));
        for (index, row) in rows.iter_mut().enumerate() {
            row.active = Some(index) == active_profile;
        }
        for (index, (label, icon)) in actions.into_iter().enumerate() {
            let mut row = Row::new(label);
            if index == 0 {
                let no_saved = saved.is_none_or(|set| set.layouts.is_empty());
                if no_saved && manual_rules()? {
                    if let Ok(layout) = capture(&live) {
                        row = layout_row(label, &layout);
                        row.active = active_profile.is_none();
                    }
                } else if let Ok((_, layout)) = automatic_layout(&live, &data, saved)
                    && validate(&layout).is_ok()
                {
                    let layout = overridden(&layout);
                    row = layout_row(label, &layout);
                    row.active = active_profile.is_none() && represents_live(&layout, &live);
                } else {
                    continue;
                }
            } else {
                row.management = true;
                row.group = "Manage layouts".into();
            }
            row.icon = icon;
            row.value = format!("action:{index}");
            rows.push(row);
        }
        Ok(rows)
    })?
    else {
        return Ok(());
    };
    let Some(action) = row.value.strip_prefix("action:") else {
        return controller(&["--".into(), row.value]);
    };
    let i = action.parse::<usize>()?;
    match i {
        0 => controller(&["auto".into()]),
        1 => arrange(),
        2 => {
            if let Some(name) = input("Save layout as", "")? {
                controller(&["capture".into(), "--".into(), name])?
            }
            Ok(())
        }
        3 => setup(&[]),
        4 | 6 => {
            if let Some(n) = menu("Select layout", &names, "config-monitors.rasi")? {
                controller(&[
                    if i == 4 { "set-default" } else { "delete" }.into(),
                    "--".into(),
                    names[n].clone(),
                ])?
            }
            Ok(())
        }
        5 => {
            if let Some(label) = input("Monitor set label", "")? {
                controller(&["label".into(), "--".into(), label])?
            }
            Ok(())
        }
        _ => {
            if menu(
                "Reset every saved layout?",
                &["Keep layouts".into(), "Back up and reset".into()],
                "config-monitors.rasi",
            )? == Some(1)
            {
                let _lock = lock("display-profile")?;
                let path = store_path()?;
                if path.exists() {
                    let backup = path.with_extension(format!(
                        "json.backup-{}",
                        SystemTime::now()
                            .duration_since(SystemTime::UNIX_EPOCH)?
                            .as_millis()
                    ));
                    fs::copy(&path, backup)?;
                }
                write_store(&Store::default())?
            }
            Ok(())
        }
    }
}
pub fn display(args: &[String]) -> Result<()> {
    let requested = match args {
        [] => return arrange(),
        [flag] if flag == "--get" => None,
        [flag, factor] if flag == "--scale" => {
            let scale: f64 = factor
                .parse()
                .map_err(|_| "Expected a positive scale factor, e.g. 1.2")?;
            if !scale.is_finite() || scale <= 0. {
                return fail("Expected a positive scale factor, e.g. 1.2");
            }
            Some(scale)
        }
        _ => return fail("Usage: arch display [--get | --scale FACTOR]"),
    };
    if let Some(scale) = requested {
        let port = update_monitor(None, MonitorChange::Scale(scale))?;
        println!("{port}: {scale}×");
    } else {
        let monitor = active_monitor(None)?;
        let port = strv(&monitor, "name");
        let current = monitor["scale"]
            .as_f64()
            .ok_or("Monitor did not report its scale")?;
        println!("{port}: {current}×");
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(crate) enum MonitorChange<'a> {
    Scale(f64),
    Mode(&'a str),
}

impl MonitorChange<'_> {
    fn field(self) -> (&'static str, String) {
        match self {
            Self::Scale(scale) => ("scale", scale.to_string()),
            Self::Mode(mode) => ("mode", lua(mode)),
        }
    }

    fn apply(self, port: &str) -> Result<()> {
        let (key, value) = self.field();
        eval(&format!(
            "hl.monitor({{ output = {}, {key} = {value} }})",
            lua(port)
        ))
    }
}

pub(crate) fn valid_scale(monitor: &Value, scale: f64) -> bool {
    scale.is_finite()
        && scale > 0.0
        && ["width", "height"].iter().all(|key| {
            monitor[*key].as_u64().is_some_and(|pixels| {
                let logical = pixels as f64 / scale;
                logical.round() >= 1.0 && (logical - logical.round()).abs() < 0.001
            })
        })
}

pub(crate) fn refresh_modes(monitor: &Value) -> Vec<&str> {
    let size = format!("{}x{}@", monitor["width"], monitor["height"]);
    array(&monitor["availableModes"])
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|mode| mode.strip_suffix("Hz"))
        .filter(|mode| {
            mode.strip_prefix(&size)
                .is_some_and(|hz| hz.parse::<f64>().is_ok_and(|hz| hz.is_finite() && hz > 0.0))
        })
        .collect()
}

fn active_monitor(port: Option<&str>) -> Result<Value> {
    monitors()?
        .into_iter()
        .find(|monitor| {
            monitor["disabled"] != true
                && port.map_or_else(
                    || monitor["focused"] == true,
                    |name| strv(monitor, "name") == name,
                )
        })
        .ok_or_else(|| match port {
            Some(port) => format!("Monitor {port} is disconnected").into(),
            None => "No focused active monitor".into(),
        })
}

pub(crate) fn set_monitor(port: &str, change: MonitorChange<'_>) -> Result<()> {
    update_monitor(Some(port), change).map(drop)
}

fn update_monitor(port: Option<&str>, change: MonitorChange<'_>) -> Result<String> {
    let _lock = lock("display-rule")?;
    let before = active_monitor(port)?;
    let port = strv(&before, "name");
    let read = || active_monitor(Some(port));
    let scale = before["scale"].as_f64().ok_or("Missing monitor scale")?;
    let refresh = before["refreshRate"]
        .as_f64()
        .ok_or("Missing refresh rate")?;
    let mode = format!("{}x{}@{refresh:.3}", before["width"], before["height"]);
    let (rollback, expected_scale, expected_refresh) = match change {
        MonitorChange::Scale(next) => {
            if (next - scale).abs() > 0.0001 && !valid_scale(&before, next) {
                return fail(
                    "This scale does not divide the monitor resolution into whole logical pixels",
                );
            }
            (MonitorChange::Scale(scale), next, refresh)
        }
        MonitorChange::Mode(next) => {
            if !refresh_modes(&before).contains(&next) {
                return fail("This refresh rate is unavailable at the current resolution");
            }
            let (_, hz) = next.split_once('@').ok_or("Invalid monitor mode")?;
            (MonitorChange::Mode(&mode), scale, hz.parse()?)
        }
    };
    let edit = scale::prepare(port, change)?;
    let verify = |monitor: &Value, scale: f64, refresh: f64| {
        ["width", "height", "x", "y", "transform"]
            .iter()
            .all(|key| before[*key] == monitor[*key])
            && monitor["scale"]
                .as_f64()
                .is_some_and(|value| (value - scale).abs() < 0.0001)
            && monitor["refreshRate"]
                .as_f64()
                .is_some_and(|value| (value - refresh).abs() < 0.015)
    };
    // Lua monitor rules take effect on a subsequent compositor frame. Hyprland
    // emits no socket event for scale-only updates, so verify this transaction
    // at the output's frame interval with the CLI's existing one-second bound.
    let interval = Duration::from_secs_f64(1.0 / refresh.clamp(1.0, 1000.0));
    let wait_for = |scale: f64, refresh: f64| -> Result<bool> {
        let deadline = std::time::Instant::now() + Duration::from_secs(1);
        loop {
            if verify(&read()?, scale, refresh) {
                return Ok(true);
            }
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                return Ok(false);
            }
            std::thread::sleep(interval.min(remaining));
        }
    };
    let changed = !verify(&before, expected_scale, expected_refresh);
    if changed {
        change.apply(port)?;
    }
    let confirm_and_save = || -> Result<()> {
        if changed && !wait_for(expected_scale, expected_refresh)? {
            return fail(format!(
                "Hyprland did not apply the requested setting on {port}"
            ));
        }
        if let Some((path, contents)) = edit {
            save(&path, contents)?;
        }
        Ok(())
    };
    if let Err(error) = confirm_and_save() {
        if changed && !read().is_ok_and(|live| verify(&live, scale, refresh)) {
            let restored = rollback.apply(port).and_then(|()| wait_for(scale, refresh));
            if !matches!(restored, Ok(true)) {
                return fail(format!(
                    "{error}. Could not restore the previous display settings"
                ));
            }
        }
        return Err(error);
    }
    Ok(port.to_owned())
}

pub fn arrange() -> Result<()> {
    let dir = state_dir()?;
    fs::create_dir_all(&dir)?;
    let path = dir.join("nwg-monitors.discard.conf");
    let _ = fs::remove_file(&path);
    let pause = dir.join("pause");
    save(&pause, std::process::id().to_string())?;
    let result = Command::new("nwg-displays").arg("-m").arg(&path).status();
    let _ = fs::remove_file(&pause);
    let status = result?;
    if !status.success() {
        return fail("nwg-displays failed");
    };
    if path.is_file() {
        controller(&["import-nwg".into(), path.to_string_lossy().into()])?
    }
    let _ = fs::remove_file(path);
    let _ = fs::remove_file(dir.join("nwg-monitors.discard.lua"));
    Ok(())
}
pub fn setup(args: &[String]) -> Result<()> {
    let live = monitors()?;
    let fp = fingerprint(&live);
    let data = store()?;
    let name = args
        .iter()
        .find(|s| s.as_str() != "--")
        .cloned()
        .unwrap_or_default();
    let mut draft = data
        .fingerprints
        .get(&fp)
        .and_then(|s| s.layouts.get(&name))
        .map(|l| assign_ports(l, &live))
        .unwrap_or(capture(&live)?);
    loop {
        let mut rows = draft
            .monitors
            .iter()
            .map(|m| {
                format!(
                    "{}: {} · {} · scale {} · {}x{}",
                    m.port,
                    if m.enabled { "On" } else { "Off" },
                    m.mode,
                    m.scale,
                    m.x,
                    m.y
                )
            })
            .collect::<Vec<_>>();
        rows.extend([
            "Primary monitor".into(),
            "Waybar outputs".into(),
            "Apply grid positions".into(),
            "Save and apply".into(),
            "Cancel".into(),
        ]);
        let Some(i) = menu("Display parameters", &rows, "config-monitors.rasi")? else {
            return Ok(());
        };
        let count = draft.monitors.len();
        if i < count {
            let fields = [
                "Enabled",
                "Mode",
                "Scale",
                "Transform",
                "Grid row",
                "Grid order",
                "Vertical alignment",
                "X",
                "Y",
            ];
            let Some(field) = menu(
                &draft.monitors[i].port,
                &fields.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                "config-monitors.rasi",
            )?
            else {
                continue;
            };
            let m = &mut draft.monitors[i];
            match field {
                0 => m.enabled = !m.enabled,
                1 => {
                    if let Some(mode) = input("Mode WIDTHxHEIGHT@REFRESH", &m.mode)? {
                        mode_dimensions(&mode)?;
                        m.mode = mode
                    }
                }
                2 => {
                    if let Some(s) = input("Scale", &m.scale.to_string())? {
                        let scale: f64 = s.parse()?;
                        if !scale.is_finite() || scale <= 0. {
                            return fail("Invalid scale");
                        };
                        m.scale = scale
                    }
                }
                3 => {
                    if let Some(s) = input("Transform 0–7", &m.transform.to_string())? {
                        let t = s.parse::<u32>()?;
                        if t > 7 {
                            return fail("Invalid transform");
                        };
                        m.transform = t
                    }
                }
                4 | 5 => {
                    let key = if field == 4 { "row" } else { "order" };
                    if let Some(s) = input(key, "1")? {
                        let v = s.parse::<i64>()?;
                        m.grid[key] = json!(v)
                    }
                }
                6 => {
                    let align = ["top", "center", "bottom"];
                    if let Some(i) = menu(
                        "Vertical alignment",
                        &align.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                        "config-monitors.rasi",
                    )? {
                        m.grid["valign"] = json!(align[i])
                    }
                }
                7 | 8 => {
                    if let Some(s) = input(if field == 7 { "X" } else { "Y" }, "0")? {
                        let n = s.parse::<i64>()?;
                        if field == 7 { m.x = n } else { m.y = n }
                    }
                }
                _ => {}
            }
            continue;
        }
        match i - count {
            0 => {
                if let Some(i) = menu(
                    "Primary monitor",
                    &draft
                        .monitors
                        .iter()
                        .map(|m| m.port.clone())
                        .collect::<Vec<_>>(),
                    "config-monitors.rasi",
                )? {
                    draft.primary = draft.monitors[i].identity.clone()
                }
            }
            1 => {
                let modes = ["all", "primary", "selected"];
                if let Some(i) = menu(
                    "Waybar placement",
                    &modes.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                    "config-monitors.rasi",
                )? {
                    draft.waybar["mode"] = json!(modes[i]);
                    if i == 2 {
                        let rows = draft
                            .monitors
                            .iter()
                            .map(|m| m.port.clone())
                            .collect::<Vec<_>>();
                        if let Some(j) = menu("Bar on monitor", &rows, "config-monitors.rasi")? {
                            draft.waybar["outputs"] = json!([draft.monitors[j].identity]);
                        }
                    }
                }
            }
            2 => grid(&mut draft)?,
            3 => {
                validate(&draft)?;
                if let Some(name) = input("Save layout as", &name)? {
                    if !valid_name(&name) {
                        return fail("Invalid layout name");
                    };
                    let _lock = lock("display-profile")?;
                    let mut data = store()?;
                    let set = data.fingerprints.entry(fp.clone()).or_default();
                    set.layouts.insert(name.clone(), draft.clone());
                    if set.default.is_empty() {
                        set.default = name.clone()
                    }
                    write_store(&data)?;
                    apply(&draft, &fp, &name, true, false)?;
                    return Ok(());
                }
            }
            _ => return Ok(()),
        }
    }
}

pub fn watcher(args: &[String]) -> Result<()> {
    if args == ["--print-socket"] {
        println!("{}", socket(true)?.display());
        return Ok(());
    }
    if !args.is_empty() {
        return fail("Unknown monitor watcher option");
    }
    fs::create_dir_all(runtime()?)?;
    let file = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(runtime()?.join("arch-monitor-watcher.lock"))?;
    if file.try_lock().is_err() {
        return Ok(());
    }
    let paused = || {
        state_dir().is_ok_and(|d| {
            let pid = text(d.join("pause"));
            pid.trim()
                .parse::<u32>()
                .is_ok_and(|p| Path::new(&format!("/proc/{p}")).exists())
        }) || status("pgrep", &["-f", "/usr/bin/nwg-displays"])
    };
    enum Change {
        Monitor(bool),
        Import,
        Stop,
    }
    let dir = config()?.join("hypr");
    let path = dir.join("monitors.conf");
    let mut watch = super::file_watch::DirectoryWatch::new()?;
    watch.add(&dir, false)?;
    let (tx, rx) = std::sync::mpsc::channel();
    let files = tx.clone();
    std::thread::spawn(move || {
        let result = (|| -> Result<()> {
            loop {
                watch.wait(None)?;
                let mut dirty = false;
                watch.drain(|p, _| dirty |= p.as_os_str().is_empty() || p == path)?;
                if dirty && files.send(Change::Import).is_err() {
                    return Ok(());
                }
            }
        })();
        if let Err(error) = result {
            eprintln!("arch: monitor file watcher: {error}");
        }
        let _ = files.send(Change::Stop);
    });
    std::thread::spawn(move || {
        let _ = events(|line| {
            if line.starts_with("monitoradded") || line.starts_with("monitorremoved") {
                tx.send(Change::Monitor(true))?;
            } else if line.starts_with("configreloaded") {
                tx.send(Change::Monitor(false))?;
            }
            Ok(())
        });
        let _ = tx.send(Change::Stop);
    });
    if !paused()
        && let Err(error) = controller(&["auto".into()])
    {
        eprintln!("arch: initial display selection: {error}");
    }
    let mut pending = None;
    let mut import = false;
    let path = config()?.join("hypr/monitors.conf");
    loop {
        let change = if pending.is_some() || import {
            match rx.recv_timeout(Duration::from_millis(1500)) {
                Ok(event) => Some(event),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
                Err(_) => break,
            }
        } else {
            Some(rx.recv()?)
        };
        match change {
            Some(Change::Stop) => break,
            Some(Change::Import) => import = true,
            Some(Change::Monitor(hardware)) => pending = Some(pending.unwrap_or(false) || hardware),
            None if paused() => continue,
            None => {
                if let Some(hardware) = pending.take()
                    && (hardware || !config_newer()?)
                {
                    for attempt in 0..3 {
                        match controller(&[if hardware { "auto" } else { "reapply" }.into()]) {
                            Ok(()) => break,
                            Err(error) => {
                                eprintln!("arch: display selection: {error}");
                                if attempt < 2 {
                                    sleep(500);
                                }
                            }
                        }
                    }
                }
                if std::mem::take(&mut import)
                    && path.is_file()
                    && let Err(error) =
                        controller(&["import-nwg".into(), path.to_string_lossy().into()])
                {
                    eprintln!("arch: import: {error}");
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn monitor(port: &str, enabled: bool) -> Monitor {
        Monitor {
            identity: port.into(),
            port: port.into(),
            enabled,
            mode: "1920x1080@60".into(),
            scale: 1.,
            transform: 0,
            x: 0,
            y: 0,
            grid: json!({"row":1,"order":1}),
            extra: BTreeMap::new(),
        }
    }
    fn layout() -> Layout {
        Layout {
            monitors: vec![monitor("eDP-1", true), monitor("DP-1", false)],
            primary: "eDP-1".into(),
            waybar: json!({"mode":"all"}),
            extra: BTreeMap::new(),
        }
    }
    #[test]
    fn quick_display_choices_preserve_resolution() {
        let monitor = json!({
            "width": 1920, "height": 1200,
            "availableModes": ["1920x1200@60.00Hz", "1920x1200@75.00Hz",
                "1920x1080@120.00Hz", "1920x1200@invalidHz"]
        });
        assert!(valid_scale(&monitor, 1.25));
        assert!(!valid_scale(&monitor, 1.75));
        assert!(!valid_scale(&monitor, f64::INFINITY));
        assert_eq!(
            refresh_modes(&monitor),
            ["1920x1200@60.00", "1920x1200@75.00"]
        );
        assert!(refresh_modes(&Value::Null).is_empty());
    }

    #[test]
    fn rejects_blank_screen_and_bad_geometry() {
        let mut l = layout();
        assert!(validate(&l).is_ok());
        l.monitors[0].enabled = false;
        assert!(validate(&l).is_err());
        l.monitors[0].enabled = true;
        l.monitors[0].scale = 0.;
        assert!(validate(&l).is_err());
        assert!(mode_dimensions("0x0@0").is_err());
    }
    #[test]
    fn grid_accounts_for_scale_and_rotation() {
        let mut l = layout();
        l.monitors[1].enabled = true;
        l.monitors[0].scale = 1.5;
        l.monitors[0].transform = 1;
        l.monitors[1].grid["order"] = json!(2);
        grid(&mut l).unwrap();
        assert_eq!(l.monitors[1].x, 720);
    }
    #[test]
    fn refuses_nwg_extras_instead_of_dropping_them() {
        let live =
            vec![json!({"name":"DP-1","width":1920,"height":1080,"refreshRate":60.,"scale":1.})];
        assert!(from_nwg("monitor=DP-1,1920x1080@60,0x0,1,mirror,eDP-1", &live).is_err());
    }
}
