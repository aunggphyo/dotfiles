//! Native Rofi menus, preferences and small media integrations.
use super::{
    runtime::*,
    session::{DEFAULT_TERMINAL, terminal_args},
    spotlight::{self, Row},
};
use crate::common::{Result, fail};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

pub fn media(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return fail("Specify --nxt, --prv, --pause or --stop");
    }
    let a = action(
        args,
        "pause",
        &["nxt", "prv", "pause", "stop", "next", "previous"],
    )?;
    let cmd = match a {
        "nxt" | "next" => "Next",
        "prv" | "previous" => "Previous",
        "stop" => "Stop",
        _ => "PlayPause",
    };
    notify("Playback", &crate::waybar::mpris::control(cmd)?);
    Ok(())
}
pub fn keybinds() -> Result<()> {
    spotlight::pick("shortcuts", shortcut_rows)?;
    Ok(())
}

fn shortcut_rows() -> Result<Vec<Row>> {
    let cache = runtime()?.join("kooldots-keybinds.txt");
    let mut content = text(&cache);
    if content.trim().is_empty() {
        let _ = eval("KOOLDOTS_KEYBIND_INDEX:write_cache()");
        content = text(&cache);
    }
    let pairs = if content.trim().is_empty() {
        array(&hypr(&["binds"])?)
            .iter()
            .map(|bind| {
                let mask = bind["modmask"].as_u64().unwrap_or(0);
                let keycode = bind["keycode"].as_u64().unwrap_or(0);
                let key = strv(bind, "key");
                let key = if key.is_empty() && keycode != 0 {
                    format!("code:{keycode}")
                } else {
                    key.to_owned()
                };
                let keys = [
                    (64, "SUPER"),
                    (4, "CTRL"),
                    (8, "ALT"),
                    (1, "SHIFT"),
                    (2, "CAPS"),
                    (16, "MOD2"),
                    (32, "MOD3"),
                    (128, "MOD5"),
                ]
                .into_iter()
                .filter(|(bit, _)| mask & bit != 0)
                .map(|(_, name)| name)
                .chain(std::iter::once(&*key))
                .collect::<Vec<_>>()
                .join("+");
                (keys, strv(bind, "description").to_owned())
            })
            .collect::<Vec<_>>()
    } else {
        content
            .lines()
            .map(|line| {
                let (keys, label) = line.split_once(" — ").unwrap_or((line, ""));
                (keys.into(), label.into())
            })
            .collect()
    };
    let mut rows = pairs
        .into_iter()
        .map(|(chord, label)| {
            let group = shortcut_group(&label);
            let keys = chord
                .split('+')
                .filter(|key| !key.is_empty())
                .map(|key| {
                    match key {
                        "SUPER" => "Super",
                        "CTRL" => "Ctrl",
                        "ALT" => "Alt",
                        "SHIFT" => "Shift",
                        "CAPS" => "Caps",
                        "SPACE" => "Space",
                        key => key,
                    }
                    .to_owned()
                })
                .collect();
            Row {
                label: if label.is_empty() { chord } else { label },
                group: group.into(),
                keys,
                ..Row::default()
            }
        })
        .collect::<Vec<_>>();
    rows.sort_by_key(|row| match row.group.as_str() {
        "Spotlight" => 0,
        "Windows & workspaces" => 1,
        "Media & hardware" => 2,
        "Screenshots" => 3,
        _ => 4,
    });
    if rows.is_empty() {
        return fail("Keybind list unavailable; reload Hyprland");
    }
    Ok(rows)
}

fn shortcut_group(description: &str) -> &'static str {
    let description = description.to_lowercase();
    if matches!(
        description.as_str(),
        "app launcher"
            | "ssh session manager"
            | "help / cheat sheet"
            | "emoji menu"
            | "web search"
            | "toggle layouts"
            | "clipboard manager"
            | "select wallpaper"
            | "wallpaper effects"
            | "search keybinds"
            | "display layouts: menu for this monitor set"
    ) {
        "Spotlight"
    } else if ["screenshot", "screen capture"]
        .iter()
        .any(|term| description.contains(term))
    {
        "Screenshots"
    } else if [
        "window",
        "workspace",
        "master",
        "dwindle",
        "column",
        "scroll",
    ]
    .iter()
    .any(|term| description.contains(term))
    {
        "Windows & workspaces"
    } else if [
        "volume",
        "brightness",
        "mute",
        "track",
        "play/pause",
        "touchpad",
    ]
    .iter()
    .any(|term| description.contains(term))
    {
        "Media & hardware"
    } else {
        "Other shortcuts"
    }
}

fn emoji_usage_path() -> Result<PathBuf> {
    Ok(env_path("XDG_STATE_HOME")
        .unwrap_or(crate::common::home()?.join(".local/state"))
        .join("rofi-emoji/usage"))
}

fn emoji_counts(path: &Path) -> BTreeMap<String, u64> {
    text(path)
        .lines()
        .filter_map(|line| {
            let (emoji, count) = line.split_once('\t')?;
            Some((emoji.to_owned(), count.parse().ok()?))
        })
        .collect()
}

fn emoji_rows(usage: &BTreeMap<String, u64>) -> Vec<Row> {
    let mut group = "";
    let mut rows = Vec::new();
    for line in include_str!("../../assets/data/emoji.txt").lines() {
        if let Some(name) = line.strip_prefix("# ") {
            group = name;
        } else if let Some((glyph, keywords)) = line.split_once(' ') {
            rows.push(Row {
                label: glyph.into(),
                detail: keywords.into(),
                group: group.into(),
                active: usage.get(glyph).is_some_and(|count| *count > 0),
                ..Row::default()
            });
        }
    }
    rows.sort_by_key(|row| std::cmp::Reverse(usage.get(&row.label).copied().unwrap_or(0)));
    rows
}

pub(crate) fn emoji_catalog(model: bool) -> Result<()> {
    let rows = emoji_rows(&emoji_counts(&emoji_usage_path()?));
    let out = std::io::stdout().lock();
    if model {
        serde_json::to_writer(out, &spotlight::snapshot("emoji", &rows, None)?)?;
    } else {
        // Existing Quickshell hosts still expect the plain catalog.
        serde_json::to_writer(out, &rows)?;
    }
    Ok(())
}

pub fn emoji() -> Result<()> {
    let path = emoji_usage_path()?;
    let selected = spotlight::pick("emoji", || Ok(emoji_rows(&emoji_counts(&path))))?;
    if let Some(row) = selected {
        if row.label.is_empty() {
            pipe("wl-copy", &[], row.value.as_bytes())?;
        } else {
            pipe("wl-copy", &[], row.label.as_bytes())?;
            let _lock = lock("emoji-usage")?;
            let mut updated = emoji_counts(&path);
            *updated.entry(row.label).or_default() += 1;
            save(
                path,
                updated
                    .iter()
                    .map(|(key, value)| format!("{key}\t{value}\n"))
                    .collect::<String>(),
            )?;
            let _ = popup_command("spotlightMenus", serde_json::json!(["refresh", "emoji"]));
        }
    }
    Ok(())
}

pub fn default_value(key: &str) -> Result<String> {
    let re = regex_lite::Regex::new(&format!(
        r#"(?m)^\s*KOOLDOTS_DEFAULTS\.{}\s*=\s*["']([^"']*)["']"#,
        regex_lite::escape(key)
    ))?;
    for p in [
        "hypr/user_configs/user_defaults.lua",
        "hypr/lua/user_defaults.lua",
    ] {
        let content = text(config()?.join(p));
        if let Some(c) = re.captures_iter(&content).last() {
            return Ok(c[1].into());
        }
    }
    Ok(match key {
        "term" => DEFAULT_TERMINAL,
        "files" => "thunar",
        "edit" => "nano",
        "search_engine" => "https://www.google.com/search?q={}",
        _ => "",
    }
    .into())
}
fn set_default(key: &str, value: Option<&str>) -> Result<()> {
    if !["edit", "visual", "term", "files", "search_engine"].contains(&key) {
        return fail("Unknown default setting");
    };
    let path = config()?.join("hypr/user_configs/user_defaults.lua");
    let prefix = format!("KOOLDOTS_DEFAULTS.{key}");
    let re = regex_lite::Regex::new(&format!(r"^\s*{}\s*=", regex_lite::escape(&prefix)))?;
    let mut lines = text(&path)
        .lines()
        .filter(|l| !re.is_match(l))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if lines.is_empty() {
        lines.push("KOOLDOTS_DEFAULTS = KOOLDOTS_DEFAULTS or {}".into())
    }
    if let Some(value) = value {
        lines.push(format!("{prefix} = {}", lua(value)))
    }
    save(path, lines.join("\n") + "\n")
}
pub fn defaults() -> Result<()> {
    let keys = ["edit", "visual", "term", "files", "search_engine"];
    loop {
        let mut rows = keys
            .iter()
            .map(|k| Ok(format!("{k}: {}", default_value(k)?)))
            .collect::<Result<Vec<_>>>()?;
        rows.push("Restore all defaults".into());
        let Some(i) = menu("Desktop defaults", &rows, "config-user-defaults.rasi")? else {
            return Ok(());
        };
        if i == keys.len() {
            for key in keys {
                set_default(key, None)?
            }
            continue;
        }
        let key = keys[i];
        let current = default_value(key)?;
        let mut candidates = if key == "search_engine" {
            vec![
                "https://www.google.com/search?q={}".into(),
                "https://duckduckgo.com/?q={}".into(),
                "https://www.startpage.com/sp/search?query={}".into(),
                "https://search.brave.com/search?q={}".into(),
                "https://www.bing.com/search?q={}".into(),
                "https://www.ecosia.org/search?q={}".into(),
                "https://kagi.com/search?q={}".into(),
            ]
        } else {
            let (category, terminal) = match key {
                "term" => ("TerminalEmulator", ""),
                "files" => ("FileManager", ""),
                "visual" => ("TextEditor", "false"),
                _ => ("TextEditor", "true"),
            };
            let mut candidates = crate::desktop::category_commands(category, terminal)?
                .into_iter()
                .filter(|s| exists(s))
                .collect::<Vec<_>>();
            if !current.is_empty() && !candidates.contains(&current) {
                candidates.insert(0, current.clone())
            }
            candidates
        };
        if key == "visual" {
            candidates.push("Clear GUI editor".into());
        }
        let mut options = vec!["Enter custom value".into(), "Restore default".into()];
        options.extend(candidates.iter().cloned());
        if let Some(choice) = menu(key, &options, "config-user-defaults.rasi")? {
            if choice == 1 {
                set_default(key, None)?;
                continue;
            }
            let value = if choice == 0 {
                input(key, &current)?
            } else if options[choice] == "Clear GUI editor" {
                Some(String::new())
            } else {
                Some(options[choice].clone())
            };
            if let Some(value) = value {
                if key == "search_engine" {
                    if !value.starts_with("https://") && !value.starts_with("http://") {
                        return fail("Search engine must be an HTTP(S) URL");
                    }
                    if !value.contains("{}") {
                        return fail("Search URL needs a {} query placeholder");
                    }
                } else if !value.is_empty() {
                    let argv = words(&value)?;
                    if argv.is_empty() || !exists(&argv[0]) {
                        return fail("Application command is not installed");
                    }
                }
                set_default(key, Some(&value))?;
                notify("Desktop defaults", &format!("{key} updated"))
            }
        }
    }
}
pub fn search(args: &[String]) -> Result<()> {
    let query = match args {
        [] => {
            let _lock = lock("web-search")?;
            if popup_command("search", serde_json::json!([]))?.is_some() {
                return Ok(());
            }
            let path = config()?.join("quickshell/web_search/shell.qml");
            let path = path.to_string_lossy();
            if status("qs", &["ipc", "-p", &path, "call", "search", "toggle"]) {
                return Ok(());
            }
            if status("qs", &["kill", "-p", &path]) {
                return Ok(());
            }
            // An exclusive Rofi keyboard grab would prevent the search from taking focus.
            let _ = status("pkill", &["-x", "rofi"]);
            return launch("qs", &["-n", "-p", &path]);
        }
        [flag, query] if flag == "--query" => query.trim(),
        _ => return fail("Usage: arch rofisearch [--query QUERY]"),
    };
    if query.is_empty() {
        return Ok(());
    }
    let engine = default_value("search_engine")?;
    let encoded = urlencoding::encode(query);
    let url = if engine.contains("{}") {
        engine.replace("{}", &encoded)
    } else {
        format!("{engine}{encoded}")
    };
    use gio::prelude::AppInfoExt;
    let handler = gio::AppInfo::default_for_uri_scheme("https");
    let browser = handler
        .as_ref()
        .and_then(|app| app.id())
        .unwrap_or_default();
    if let Ok(clients) = hypr(&["clients"]) {
        let id = browser.trim_end_matches(".desktop").to_lowercase();
        if !id.is_empty()
            && let Some(c) = array(&clients)
                .iter()
                .filter(|c| {
                    ["class", "initialClass"]
                        .iter()
                        .any(|k| strv(c, k).eq_ignore_ascii_case(&id))
                })
                .min_by_key(|c| c["focusHistoryID"].as_u64().unwrap_or(u64::MAX))
        {
            let _ = eval(&format!(
                "hl.dispatch(hl.dsp.focus({{ window = {} }}))",
                lua(&format!("address:{}", strv(c, "address")))
            ));
        }
    }
    if let Some(handler) = handler {
        handler.launch_uris(&[&url], gio::AppLaunchContext::NONE)?;
        Ok(())
    } else {
        launch("xdg-open", &[&url])
    }
}

pub fn clock() -> Result<()> {
    let _lock = lock("clock-format")?;
    let base = config()?.join("waybar");
    for name in ["modules", "modulescustom", "config"] {
        let path = base.join(name);
        if !path.is_file() {
            continue;
        }
        let original = text(&path);
        if original.contains("%I") {
            save(&path, original.replace("%I", "%H").replace(" %p", ""))?
        } else if original.contains("%H") {
            save(&path, original.replace("%H", "%I").replace("%M", "%M %p"))?
        }
    }
    let _ = run("pkill", &["-SIGUSR2", "-x", "waybar"]);
    Ok(())
}
pub fn weather_units() -> Result<()> {
    let path = config()?.join("hypr/user_configs/user_env.lua");
    let original = text(&path);
    let re = regex_lite::Regex::new(
        r#"(?m)^\s*hl\.env\(\s*["']WEATHER_UNITS["']\s*,\s*["']([^"']*)["']\s*\).*$"#,
    )?;
    let imperial = re
        .captures_iter(&original)
        .last()
        .map(|c| c[1].eq_ignore_ascii_case("imperial"))
        .unwrap_or(env::var("WEATHER_UNITS").as_deref() == Ok("imperial"));
    let next = if imperial { "metric" } else { "imperial" };
    let line = format!("hl.env(\"WEATHER_UNITS\", \"{next}\")");
    let mut updated = re.replace_all(&original, "").into_owned();
    updated.push_str(&format!("\n{line}\n"));
    save(path, updated)?;
    run(
        "systemctl",
        &[
            "--user",
            "set-environment",
            &format!("WEATHER_UNITS={next}"),
        ],
    )?;
    hypr_command(&["reload"])?;
    let _ = background(&["weather"]);
    notify("Weather units", next);
    Ok(())
}

pub fn starship() -> Result<()> {
    let c = config()?;
    let files = super::wallpaper::scan(&c.join("starship"), &["toml"])?;
    let mut rows = files
        .iter()
        .map(|p| p.file_name().unwrap_or_default().to_string_lossy().into())
        .collect::<Vec<_>>();
    let backup = c.join("starship.toml.original");
    if backup.is_file() {
        rows.push("Restore original prompt".into())
    }
    let Some(i) = menu("Starship prompt", &rows, "config-starship.rasi")? else {
        return Ok(());
    };
    let dest = c.join("starship.toml");
    if i == files.len() {
        save(&dest, fs::read(backup)?)?
    } else {
        if dest.is_file() && !fs::symlink_metadata(&dest)?.is_symlink() {
            fs::copy(&dest, &backup)?;
        }
        if fs::symlink_metadata(&dest).is_ok() {
            fs::remove_file(&dest)?
        }
        std::os::unix::fs::symlink(files[i].canonicalize()?, dest)?
    }
    Ok(())
}
pub fn zsh_theme() -> Result<()> {
    let home = crate::common::home()?;
    let omz = env_path("ZSH").unwrap_or(home.join(".oh-my-zsh"));
    let custom = env_path("ZSH_CUSTOM").unwrap_or(omz.join("custom"));
    let mut themes = super::wallpaper::scan(&omz.join("themes"), &["zsh-theme"])?;
    themes.extend(super::wallpaper::scan(
        &custom.join("themes"),
        &["zsh-theme"],
    )?);
    let rows = themes
        .iter()
        .map(|p| p.file_stem().unwrap_or_default().to_string_lossy().into())
        .collect::<Vec<_>>();
    let Some(i) = menu("Zsh theme", &rows, "config-zsh-theme.rasi")? else {
        return Ok(());
    };
    let path = home.join(".zshrc");
    let original = fs::read_to_string(&path)?;
    let re = regex_lite::Regex::new(r"(?m)^\s*(?:export\s+)?ZSH_THEME=.*$")?;
    let line = format!("ZSH_THEME='{}'", rows[i].replace('\'', "'\\''"));
    let updated = if re.is_match(&original) {
        re.replace_all(&original, line.as_str()).into_owned()
    } else {
        original.clone() + "\n" + &line + "\n"
    };
    save(home.join(".zshrc.arch-theme-backup"), original)?;
    save(path, updated)?;
    notify("Zsh theme", "Applied; restart your terminal");
    Ok(())
}
pub fn calculator() -> Result<()> {
    let _lock = lock("calculator")?;
    while let Some(expr) = input("Calculator", "")? {
        let result = output("qalc", &["-t", &expr])?;
        pipe("wl-copy", &[], result.as_bytes())?;
        notify("Calculator", &result)
    }
    Ok(())
}
pub fn music() -> Result<()> {
    let choices = [
        "Online stations",
        "Local music",
        "Shuffle local music",
        "Stop music",
        "Manage stations",
    ];
    let Some(i) = menu(
        "Music",
        &choices.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        "config-rofi-beats-menu.rasi",
    )?
    else {
        return Ok(());
    };
    let path = config()?.join("hypr/rofi/online_music.list");
    let mut stations = text(&path)
        .lines()
        .filter_map(|l| l.split_once('|'))
        .map(|(a, b)| (a.to_owned(), b.to_owned()))
        .collect::<Vec<_>>();
    match i {
        0 => {
            if let Some(i) = menu(
                "Stations",
                &stations.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>(),
                "config-rofi-beats.rasi",
            )? {
                launch("mpv", &["--no-video", "--shuffle", "--", &stations[i].1])?
            }
        }
        1 => {
            let files = super::wallpaper::scan(
                &crate::common::home()?.join("Music"),
                &["mp3", "flac", "wav", "ogg", "mp4"],
            )?;
            if let Some(i) = menu(
                "Local music",
                &files
                    .iter()
                    .map(|p| p.file_name().unwrap_or_default().to_string_lossy().into())
                    .collect::<Vec<_>>(),
                "config-rofi-beats.rasi",
            )? {
                launch(
                    "mpv",
                    &[
                        "--no-video",
                        "--loop-playlist",
                        "--",
                        &files[i].to_string_lossy(),
                    ],
                )?
            }
        }
        2 => launch(
            "mpv",
            &[
                "--no-video",
                "--shuffle",
                "--loop-playlist",
                "--",
                &crate::common::home()?.join("Music").to_string_lossy(),
            ],
        )?,
        3 => {
            let _ = run("pkill", &["-x", "mpv"]);
        }
        _ => {
            let options = vec!["Add station".into(), "Remove station".into()];
            if let Some(i) = menu("Manage stations", &options, "config-rofi-beats-menu.rasi")? {
                if i == 0 {
                    if let Some(name) = input("Station name", "")?
                        && let Some(url) = input("Station URL", "")?
                    {
                        if name.contains(['|', '\n']) || url.contains(['|', '\n']) {
                            return fail("Invalid station entry");
                        }
                        stations.push((name, url));
                    }
                } else if let Some(i) = menu(
                    "Remove station",
                    &stations.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>(),
                    "config-rofi-beats-menu.rasi",
                )? {
                    stations.remove(i);
                }
                save(
                    path,
                    stations
                        .iter()
                        .map(|(a, b)| format!("{a}|{b}\n"))
                        .collect::<String>(),
                )?
            }
        }
    }
    Ok(())
}

pub fn edit(path: &Path) -> Result<()> {
    let visual = default_value("visual")?;
    let editor = if visual.is_empty() {
        default_value("edit")?
    } else {
        visual
    };
    let mut argv = words(&editor)?;
    if argv.is_empty() {
        argv.push("nano".into())
    }
    let tui = ["nvim", "vim", "nano", "hx", "helix", "micro", "emacs"].contains(&argv[0].as_str());
    let mut cmd = if tui {
        let mut term = words(&default_value("term")?)?;
        if term.is_empty() {
            term.push(DEFAULT_TERMINAL.into())
        }
        let mut c = Command::new(&term[0]);
        let options: Vec<_> = term[1..].iter().map(String::as_str).collect();
        let payload: Vec<_> = argv.iter().map(String::as_str).collect();
        c.args(terminal_args(&term[0], &options, &payload));
        c
    } else {
        let mut c = Command::new(&argv[0]);
        c.args(&argv[1..]);
        c
    };
    let result = cmd.arg(path).status()?;
    if !result.success() {
        return fail("Editor failed");
    }
    if path.extension().is_some_and(|s| s == "lua") {
        run("luac", &["-p", &path.to_string_lossy()])?
    }
    Ok(())
}
pub fn quick_settings(args: &[String]) -> Result<()> {
    if let [flag, path] = args
        && flag == "--check-lua"
    {
        return run("luac", &["-p", path]);
    }
    if !args.is_empty() {
        return fail("Invalid quick settings options");
    }
    let user = [
        ("Manage User Defaults", ""),
        ("Edit User Defaults", "user_defaults.lua"),
        ("Edit User Keybinds", "user_keybinds.lua"),
        ("Edit User ENV variables", "user_env.lua"),
        ("Edit User Startup Apps", "user_startup.lua"),
        ("Edit User Window Rules", "user_window_rules.lua"),
        ("Edit User Layer Rules", "user_layer_rules.lua"),
        ("Edit User Settings", "user_settings.lua"),
        ("Edit User Decorations", "user_decorations.lua"),
        ("Edit User Animations", "user_animations.lua"),
        ("Edit User Laptop Settings", "user_laptops.lua"),
        ("Edit User Monitor config", "monitors.lua"),
    ];
    let system = [
        ("Edit System Default Keybinds", "system_keybinds.lua"),
        ("Edit System Default Startup Apps", "system_startup.lua"),
        (
            "Edit System Default Window Rules",
            "system_window_rules.lua",
        ),
        ("Edit System Default Layer Rules", "system_layer_rules.lua"),
        ("Edit System Default Settings", "system_settings.lua"),
    ];
    let actions = [
        ("Update Dotfiles", "update-dotfiles"),
        ("Select Hyprview Layout", "select-hyprview-layout"),
        ("Toggle Waybar Weather units", "toggle-weather-waybar-units"),
        ("Toggle Waybar Clock", "togglewaybartime"),
        ("Toggle Game Mode", "gamemode"),
        ("Change Starship Prompt", "changestarshipprompt"),
        ("Set SDDM Wallpaper", "sddm-wallpaper"),
        (
            "Display · Monitor Scale, Resolution and Arrangement",
            "arrange-monitors",
        ),
        ("GTK Settings", "nwg-look"),
        ("Qt6 Settings", "qt6ct"),
        ("Qt5 Settings", "qt5ct"),
        ("Set Hyprlock Wallpaper", "hyprlockwallpaperselect"),
        ("Choose Monitor Profiles", "displayprofilemenu"),
        ("Search for Keybinds", "keybinds"),
        ("Rainbow Borders Mode", "rainbow-menu"),
    ];
    let rows = user
        .iter()
        .map(|(label, _)| label.to_string())
        .chain(system.iter().map(|(label, _)| label.to_string()))
        .chain(actions.iter().map(|(label, _)| label.to_string()))
        .collect::<Vec<_>>();
    let Some(i) = menu("Desktop settings", &rows, "config-edit.rasi")? else {
        return Ok(());
    };
    if i < user.len() {
        if i == 0 {
            return defaults();
        }
        return edit(&config()?.join("hypr/user_configs").join(user[i].1));
    }
    let i = i - user.len();
    if i < system.len() {
        return edit(&config()?.join("hypr/configs").join(system[i].1));
    }
    match actions[i - system.len()].1 {
        "update-dotfiles" => crate::install::update::launch(),
        "arrange-monitors" => super::displays::arrange(),
        "nwg-look" | "qt6ct" | "qt5ct" => launch(actions[i - system.len()].1, &[]),
        "rainbow-menu" => rainbow_menu(),
        command => own(&[command]),
    }
}

pub fn rainbow_startup() -> Result<()> {
    let mode = text(config()?.join("hypr/user_scripts/rainbow-borders.mode"));
    match mode.trim() {
        "low_cpu" => {
            let _ = background(&["rainbowborders-low-cpu"]);
        }
        "rainbow" | "gradient_flow" | "wallust_random" => rainbow(&["--run-once".into()])?,
        _ => {}
    }
    Ok(())
}
fn rainbow_menu() -> Result<()> {
    let modes = [
        "disabled",
        "wallust_random",
        "rainbow",
        "gradient_flow",
        "low_cpu",
    ];
    let Some(i) = menu(
        "Rainbow borders",
        &modes.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        "config-edit.rasi",
    )?
    else {
        return Ok(());
    };
    save(
        config()?.join("hypr/user_scripts/rainbow-borders.mode"),
        format!("{}\n", modes[i]),
    )?;
    let pid = text(runtime()?.join("arch-rainbow.pid"));
    if pid.trim().parse::<u32>().is_ok() {
        let args = fs::read(format!("/proc/{}/cmdline", pid.trim())).unwrap_or_default();
        if args
            .split(|b| *b == 0)
            .any(|arg| arg == b"rainbowborders-low-cpu")
        {
            let _ = run("kill", &["-TERM", pid.trim()]);
        }
    }
    if i == 0 {
        hypr_command(&["reload"])?
    } else {
        rainbow_startup()?
    }
    Ok(())
}
pub fn rainbow(args: &[String]) -> Result<()> {
    if args
        .iter()
        .any(|s| !matches!(s.as_str(), "--run-once" | "--once" | "-1"))
    {
        return fail("Invalid rainbow option");
    };
    let once = !args.is_empty() || env::var("RB_ONCE").as_deref() == Ok("1");
    fs::create_dir_all(runtime()?)?;
    let file = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(runtime()?.join("arch-rainbow.lock"))?;
    if !once && file.try_lock().is_err() {
        return Ok(());
    }
    let fallback = "0xffff0000 0xffff8000 0xffffff00 0xff80ff00 0xff00ff00 0xff00ff80 0xff00ffff 0xff0080ff 0xff0000ff 0xff8000ff";
    let mode = text(config()?.join("hypr/user_scripts/rainbow-borders.mode"));
    let mut palette = vec![];
    if ["wallust_random", "gradient_flow"].contains(&mode.trim()) {
        let data = text(config()?.join("hypr/wallust/wallust-hyprland.conf"));
        let re = regex_lite::Regex::new(r"(?m)^\$color[0-9]+\s*=\s*(.+)$")?;
        palette = re
            .captures_iter(&data)
            .map(|c| c[1].trim().to_owned())
            .collect();
    }
    let colors = if let Ok(colors) = env::var("RB_COLORS") {
        colors
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    } else if palette.len() >= 16 && mode.trim() == "gradient_flow" {
        (0..10)
            .map(|i| {
                palette[match i {
                    0 => 15,
                    1 | 9 => 14,
                    2 | 8 => 13,
                    _ => 10,
                }]
                .clone()
            })
            .collect()
    } else if !palette.is_empty() {
        let offset = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .subsec_nanos() as usize;
        (0..10)
            .map(|i| palette[(offset.wrapping_add(i * 7)) % palette.len()].clone())
            .collect()
    } else {
        fallback.split_whitespace().map(str::to_owned).collect()
    };
    let colors = colors.iter().map(|s| lua(s)).collect::<Vec<_>>().join(", ");
    let mut angle = env::var("RB_START_DEG")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0)
        % 360;
    let step = env::var("RB_STEP_DEG")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(10)
        % 360;
    let interval = env::var("RB_INTERVAL")
        .ok()
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|n| n.is_finite() && *n >= 0.05 && *n <= 60.)
        .unwrap_or(1.);
    let target = env::var("RB_TARGET").unwrap_or_else(|_| "general:col.active_border".into());
    let field = match target.as_str() {
        "general:col.active_border" => "active_border",
        "general:col.inactive_border" => "inactive_border",
        _ => return fail("Unsupported border target"),
    };
    let previous = if !once && env::var("RB_RESTORE").as_deref() != Ok("0") {
        hypr(&["getoption", &target])
            .ok()
            .and_then(|v| v["str"].as_str().map(str::to_owned))
    } else {
        None
    };
    if !once {
        handle_signals();
    }
    if !once {
        save(
            runtime()?.join("arch-rainbow.pid"),
            std::process::id().to_string(),
        )?
    }
    while running() {
        eval(&format!(
            "hl.config({{ general = {{ col = {{ {field} = {{ colors = {{ {colors} }}, angle = {angle} }} }} }} }})"
        ))?;
        if once {
            return Ok(());
        }
        angle = (angle + step) % 360;
        std::thread::sleep(std::time::Duration::from_secs_f64(interval));
    }
    if let Some(previous) = previous {
        let _ = eval(&format!(
            "hl.config({{ general = {{ col = {{ {field} = {} }} }} }})",
            lua(&previous)
        ));
    }
    let _ = fs::remove_file(runtime()?.join("arch-rainbow.pid"));
    Ok(())
}
