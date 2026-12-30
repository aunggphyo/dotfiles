mod repository;
pub(crate) mod validation;
pub use repository::rebuild;

use crate::common::*;
use regex_lite::Regex;
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
};

// Strip JSONC comments/trailing commas without altering quoted URLs or strings.
pub fn jsonc(text: &str) -> Result<Value> {
    let chars: Vec<char> = text.chars().collect();
    let mut clean = String::new();
    let mut i = 0;
    let mut quoted = false;
    while i < chars.len() {
        let c = chars[i];
        if quoted {
            clean.push(c);
            if c == '\\' && i + 1 < chars.len() {
                i += 1;
                clean.push(chars[i]);
            } else if c == '"' {
                quoted = false;
            }
        } else if c == '"' {
            quoted = true;
            clean.push(c);
        } else if c == '/' && chars.get(i + 1) == Some(&'/') {
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            clean.push('\n');
        } else if c == '/' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            if i + 1 >= chars.len() {
                return fail("Unclosed JSONC comment");
            }
            i += 1;
            clean.push(' ');
        } else {
            clean.push(c);
        }
        i += 1;
    }
    let chars: Vec<char> = clean.chars().collect();
    let mut output = String::new();
    let mut i = 0;
    let mut quoted = false;
    while i < chars.len() {
        let c = chars[i];
        if quoted {
            output.push(c);
            if c == '\\' && i + 1 < chars.len() {
                i += 1;
                output.push(chars[i]);
            } else if c == '"' {
                quoted = false;
            }
        } else if c == '"' {
            quoted = true;
            output.push(c);
        } else if c == ',' {
            let next = chars[i + 1..].iter().find(|c| !c.is_whitespace());
            if !matches!(next, Some('}' | ']')) {
                output.push(c);
            }
        } else {
            output.push(c);
        }
        i += 1;
    }
    Ok(serde_json::from_str(&output)?)
}
fn active_text(p: &Path) -> String {
    let Ok(text) = fs::read_to_string(p) else {
        return String::new();
    };
    let text = Regex::new(r"/\*[\s\S]*?\*/")
        .unwrap()
        .replace_all(&text, "");
    text.lines()
        .filter(|line| {
            !["#", "--", "//"]
                .iter()
                .any(|prefix| line.trim_start().starts_with(prefix))
        })
        .collect::<Vec<_>>()
        .join("\n")
}
fn excluded(p: &Path) -> bool {
    // Upstream extras unused by the bundled Quickshell configurations.
    if p.ends_with("hypr/rofi/config-ssh.rasi")
        || p.ends_with("quickshell/overview/assets/image.png")
        || p.ends_with("quickshell/qs_hyprview/qs-hyprview-template.qml")
    {
        return true;
    }
    p.components().any(|c| {
        [".git", "__pycache__", "tests"]
            .iter()
            .any(|s| c.as_os_str() == *s)
    })
}
fn add(home: &Path, relative: &str, selected: &mut BTreeSet<PathBuf>) -> Result<()> {
    let p = home.join(relative);
    if p.is_file() || is_link(&p) {
        selected.insert(p);
    } else if p.is_dir() {
        for file in walk(&p)? {
            let name = file.to_string_lossy();
            if (file.is_file() || (is_link(&file) && file.is_dir()))
                && !excluded(&file)
                && !["~", ".pyc", ".bak"].iter().any(|s| name.ends_with(s))
            {
                selected.insert(file);
            }
        }
    }
    Ok(())
}
pub struct Selection {
    pub files: BTreeSet<PathBuf>,
    pub generated: HashMap<PathBuf, String>,
}

pub fn collect(home: &Path) -> Result<Selection> {
    let mut selected = BTreeSet::new();
    let mut generated = HashMap::new();
    let hypr = home.join(".config/hypr");
    let waybar = if home.join(".config/waybar/config").is_file() {
        ".config/waybar"
    } else {
        ".config/hypr/waybar"
    };
    let calendar = if home.join(".config/waybar/calendar/shell.qml").is_file() {
        ".config/waybar/calendar"
    } else {
        ".config/quickshell/waybar_calendar"
    };
    add(home, calendar, &mut selected)?;
    for name in [
        "popup.css",
        "appearance.css",
        "radius.css",
        "icons",
        "wallust/colors-waybar.css",
    ] {
        add(home, &format!("{waybar}/{name}"), &mut selected)?;
    }
    add(home, ".config/pacman/mirrorlist", &mut selected)?;
    // Native menus use these assets directly; filenames no longer appear in shell callers.
    if let Ok(files) = fs::read_dir(home.join(".config/hypr/rofi")) {
        for file in files {
            let path = file?.path();
            if path.extension().is_some_and(|s| s == "rasi") && !excluded(&path) {
                selected.insert(path);
            }
        }
    }
    // Capture pre-migration homes under the canonical Arch repository paths.
    let notification_icons = if home.join(".config/arch/notifications/icons").exists() {
        ".config/arch/notifications/icons"
    } else {
        ".config/nox/notifications/icons"
    };
    add(home, notification_icons, &mut selected)?;
    add(home, ".config/arch/notifications/sounds/minimal", &mut selected)?;
    for name in ["config.json", "style.css"] {
        let path = notification_file(&home.join(".config"), name);
        if path.is_file() {
            selected.insert(path);
        }
    }
    add(home, ".config/arch/icons", &mut selected)?;
    add(home, ".local/share/fonts/ArchLucide.ttf", &mut selected)?;

    for name in [
        "hyprland.lua",
        "hypridle.conf",
        "hyprlock.conf",
        "hyprlock-1080p.conf",
        "hyprlock-2k.conf",
    ] {
        add(home, &format!(".config/hypr/{name}"), &mut selected)?;
    }
    for folder in ["configs", "user_configs"] {
        if hypr.join(folder).is_dir() {
            for entry in fs::read_dir(hypr.join(folder))? {
                let p = entry?.path();
                if p.extension().is_some_and(|s| s == "lua") {
                    selected.insert(p);
                }
            }
        }
    }
    for name in [
        "ghostty.conf",
        "hyprview-layout.conf",
        "display-layouts.json",
    ] {
        add(
            home,
            &format!(".config/hypr/user_configs/{name}"),
            &mut selected,
        )?;
    }
    for (_, file) in DESKTOP_FILES {
        add(home, file, &mut selected)?;
    }
    add(home, ".zshrc", &mut selected)?;
    add(home, ".config/hypr/lock-assets", &mut selected)?;
    add(home, ".config/arch/lockscreen", &mut selected)?;
    for root in [
        "quickshell/overview",
        "quickshell/qs_hyprview",
        "quickshell/shared",
        "quickshell/battery_menu",
        "quickshell/app_launcher",
        "quickshell/workspace_layout",
        "quickshell/web_search",
        "quickshell/wallpaper_picker",
        "quickshell/spotlight_menus",
        "quickshell/qml_color.json",
        "quickshell/config.json",
        "sddm",
        "mpv",
        "systemd/system/arch-docker-bridges.service",
        "systemd/user/arch-notify.service",
        "systemd/user/waybar.service.d/tooltips.conf",
        "systemd/user/xdg-desktop-portal-gtk.service.d/chooser.conf",
        "wlogout/layout",
        "wlogout/style.css",
        "wlogout/popup.css",
        "hypr/radius.lua",
        "cava/config",
        "swappy/config",
        "fontconfig/conf.d/60-desktop-font.conf",
        "fontconfig/conf.d/61-arch-lucide.conf",
        "ghostty/config",
        "ghostty/wallust.conf",
        "xdg-terminals.list",
        "fcitx5/config",
        "fcitx5/profile",
        "fcitx5/conf/classicui.conf",
        "Thunar/accels.scm",
        "Thunar/uca.xml",
        "xfce4/helpers.rc",
        "gtk-3.0/bookmarks",
        "xfce4/xfconf/xfce-perchannel-xml/thunar.xml",
        "gtk-3.0/settings.ini",
        "gtk-3.0/gtk.css",
        "gtk-4.0/settings.ini",
        "gtk-4.0/gtk.css",
        "kdeglobals",
        "hyprland-mimeapps.list",
        "qt5ct/qt5ct.conf",
        "qt6ct/qt6ct.conf",
        "Kvantum/kvantum.kvconfig",
        "Kvantum/catppuccin-mocha-blue",
        "starship.toml",
        "zathura/zathurarc",
        "zed/settings.json",
        "zed/keymap.json",
        "zed/themes",
        "zsh/setup.zsh",
    ] {
        add(home, &format!(".config/{root}"), &mut selected)?;
    }
    // Retain only icons named by the selected power-menu stylesheet, not the
    // unused icon gallery from the upstream installer.
    let power_style = home.join(".config/wlogout/style.css");
    if power_style.exists() {
        let css = fs::read_to_string(&power_style)?;
        // CSS selectors start with '#'; they are not shell-style comments.
        let text = Regex::new(r"/\*[\s\S]*?\*/")?.replace_all(&css, "");
        for icon in walk(&home.join(".config/wlogout/icons"))? {
            if icon.is_file()
                && icon
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|name| text.contains(name))
            {
                selected.insert(icon);
            }
        }
    }
    // Older installs can leave the original popup module beside shared/motion.
    let quickshell = home.join(".config/quickshell");
    let shared = quickshell.join("shared");
    if selected.contains(&shared.join("motion/qmldir")) {
        for name in [
            "AnchoredPopup.qml",
            "PopupMotion.qml",
            "PopupTransition.qml",
            "TooltipLease.qml",
            "qmldir",
        ] {
            selected.remove(&shared.join(name));
        }
        selected.retain(|p| !(p.starts_with(&quickshell) && p.ends_with("PopupDefaults.js")));
    }
    let config = home.join(waybar).join("config");
    let layout = jsonc(&fs::read_to_string(&config)?)?;
    let mut banks = Vec::new();
    let mut owners = HashMap::new();
    if let Some(includes) = layout["include"].as_array() {
        for include in includes {
            let source = PathBuf::from(
                include
                    .as_str()
                    .ok_or("Invalid Waybar include")?
                    .replace("$HOME", home.to_str().ok_or("Non-UTF8 home")?),
            );
            let bank = jsonc(&fs::read_to_string(&source)?)?;
            for key in bank.as_object().ok_or("Invalid Waybar module bank")?.keys() {
                owners.entry(key.clone()).or_insert(banks.len());
            }
            banks.push((source, bank));
        }
    }
    let mut pending = vec![];
    for side in ["left", "center", "right"] {
        if let Some(modules) = layout[format!("modules-{side}")].as_array() {
            pending.extend(modules.iter().filter_map(Value::as_str).map(str::to_owned));
        }
    }
    let mut needed = HashSet::new();
    while let Some(name) = pending.pop() {
        let key = if owners.contains_key(&name) {
            name
        } else {
            name.split('#').next().unwrap().to_owned()
        };
        if needed.contains(&key) {
            continue;
        }
        let Some(&index) = owners.get(&key) else {
            continue;
        };
        needed.insert(key.clone());
        if let Some(modules) = banks[index].1[&key]["modules"].as_array() {
            pending.extend(modules.iter().filter_map(Value::as_str).map(str::to_owned));
        }
    }
    for (source, mut bank) in banks {
        // Keep the original JSON spelling (including mixed Unicode escapes)
        // when the module bank already contains only active entries.
        let modules = bank.as_object_mut().unwrap();
        let count = modules.len();
        modules.retain(|k, _| needed.contains(k));
        if modules.len() != count {
            generated.insert(source.clone(), serde_json::to_string_pretty(&bank)? + "\n");
        }
        selected.insert(source);
    }
    for p in [config, home.join(waybar).join("style.css")] {
        selected.insert(p.canonicalize()?);
        selected.insert(p);
    }
    let mut candidates = vec![];
    for folder in [
        "lua",
        "scripts",
        "user_scripts",
        "rofi",
        "wallust",
        "monitor_profiles",
    ] {
        for p in walk(&hypr.join(folder))? {
            if p.is_file()
                && !is_link(&p)
                && !excluded(&p)
                && p.extension().is_some_and(|s| {
                    ["lua", "rasi", "conf", "toml", "json", "css", "png", "svg"]
                        .iter()
                        .any(|ext| s == *ext)
                })
            {
                candidates.push(p);
            }
        }
    }
    for p in walk(&home.join(notification_icons))? {
        if p.is_file() && !excluded(&p) {
            candidates.push(p);
        }
    }
    {
        let name = "rofi-emacs-keybinds";
        let p = hypr.join("scripts").join(name);
        if p.is_file() {
            candidates.push(p);
        }
    }
    for name in ["wallust.toml", "wallust-hyprland.conf"] {
        add(home, &format!(".config/hypr/wallust/{name}"), &mut selected)?;
    }
    add(home, ".config/hypr/wallust/templates", &mut selected)?;
    let module_re = Regex::new(r#"load_module\("([\w-]+)"\)"#)?;
    loop {
        let text = selected
            .iter()
            .map(|p| generated.get(p).cloned().unwrap_or_else(|| active_text(p)))
            .collect::<Vec<_>>()
            .join("\n");
        let mut additions: BTreeSet<_> = candidates
            .iter()
            .filter(|p| {
                !selected.contains(*p)
                    && text.contains(p.file_name().unwrap().to_str().unwrap_or("\0"))
            })
            .cloned()
            .collect();
        for capture in module_re.captures_iter(&text) {
            let p = hypr.join("lua").join(format!("{}.lua", &capture[1]));
            if !selected.contains(&p) {
                additions.insert(p);
            }
        }
        if additions.is_empty() {
            break;
        }
        for p in additions {
            if !p.exists() {
                return fail(format!("Missing runtime dependency: {}", p.display()));
            }
            selected.insert(p);
        }
    }
    for entry in fs::read_dir(hypr.join("rofi"))? {
        let p = entry?.path();
        let name = p.file_name().unwrap().to_string_lossy();
        if name.starts_with(".current_wallpaper")
            && !name.starts_with(".current_wallpaper_HEADLESS-")
            && is_link(&p)
            && p.exists()
        {
            let target = p.canonicalize()?;
            if !target.starts_with(home.join("Pictures")) {
                return fail(format!(
                    "Wallpaper outside Pictures requires manual review: {}",
                    target.display()
                ));
            }
            selected.insert(p);
            selected.insert(target);
        }
    }
    for name in [".wallpaper_current", ".wallpaper_modified"] {
        add(
            home,
            &format!(".config/hypr/wallpaper_effects/{name}"),
            &mut selected,
        )?;
    }
    for root in ["ghostty", "qt5ct", "qt6ct", "gtk-3.0", "gtk-4.0"] {
        let base = home.join(".config").join(root);
        let text = selected
            .iter()
            .filter(|p| p.starts_with(&base))
            .map(|p| active_text(p))
            .collect::<Vec<_>>()
            .join("\n");
        for p in walk(&base)? {
            if p.is_file()
                && (text.contains(p.file_name().unwrap().to_str().unwrap_or("\0"))
                    || text.contains(p.strip_prefix(&base)?.to_str().unwrap_or("\0")))
            {
                selected.insert(p);
            }
        }
    }
    let startup = hypr.join("lua/startup.lua");
    generated.insert(startup.clone(), fs::read_to_string(startup)?.replace(
        "  \"$HOME/.config/hypr/initial-boot.sh\",",
        "  -- \"$HOME/.config/hypr/initial-boot.sh\", -- Stock theme reset excluded from this snapshot."));
    for name in ["decorations.lua", "laptops.lua", "settings.lua"] {
        let p = hypr.join("lua").join(name);
        if selected.contains(&p) {
            let refs = selected
                .iter()
                .filter(|other| *other != &p)
                .map(|p| active_text(p))
                .collect::<Vec<_>>()
                .join("\n");
            let re = Regex::new(&format!("[\"/]{}[\"']", regex_lite::escape(name)))?;
            if !re.is_match(&refs) {
                selected.remove(&p);
            }
        }
    }
    Ok(Selection {
        files: selected,
        generated,
    })
}
pub fn snapshot(home: &Path, output: &Path) -> Result<()> {
    if home.starts_with(output) {
        return fail("Snapshot output must not contain the source home.");
    }
    let selection = collect(home)?;
    let manifest_path = output.join("snapshot.json");
    let old: Manifest = if manifest_path.exists() {
        read_json(&manifest_path)?
    } else {
        Manifest {
            format: 1,
            files: vec![],
        }
    };
    let mut sources = Vec::new();
    let mut mapped_paths = HashSet::new();
    for source in &selection.files {
        let relative = source
            .strip_prefix(home)?
            .to_str()
            .ok_or("Non-UTF8 source path")?;
        valid_path(relative)?;
        let mapped = repository_path(Path::new(relative));
        // A deployment can leave the old spelling alongside the installed file.
        if mapped != Path::new(relative)
            && mapped.starts_with(".config")
            && selection.files.contains(&home.join(&mapped))
        {
            continue;
        }
        if !mapped_paths.insert(mapped.clone()) {
            return fail(format!(
                "Multiple selected files map to {}",
                mapped.display()
            ));
        }
        check_parents(output, &output.join(mapped))?;
        if is_link(source) {
            let resolved = source.canonicalize()?;
            let captured = selection.files.contains(&resolved)
                || (resolved.is_dir()
                    && selection
                        .files
                        .range(resolved.clone()..)
                        .next()
                        .is_some_and(|entry| entry.starts_with(&resolved)));
            if !captured {
                return fail(format!("Uncaptured symlink target: {}", source.display()));
            }
        }
        sources.push(source);
    }
    for entry in &old.files {
        valid_path(&entry.path)?;
        check_parents(output, &output.join(&entry.path))?;
    }
    let mut files = vec![];
    for source in sources {
        let target = output.join(repository_path(source.strip_prefix(home)?));
        mkdir(target.parent().unwrap())?;
        if is_link(&target) {
            fs::remove_file(&target)?;
        }
        if is_link(source) {
            let resolved = source.canonicalize()?;
            let link = relative(
                target.parent().unwrap(),
                &output.join(repository_path(resolved.strip_prefix(home)?)),
            );
            if exists(&target) {
                fs::remove_file(&target)?;
            }
            symlink(link, &target)?;
        } else {
            let bytes = fs::read(source)?;
            let text = selection
                .generated
                .get(source)
                .map(String::as_str)
                .or_else(|| std::str::from_utf8(&bytes).ok());
            if source.starts_with(home.join("Pictures")) {
                fs::write(&target, &bytes)?;
            } else if let Some(text) = text {
                fs::write(
                    &target,
                    crate::workflows::migrate_config(
                        text,
                        target.extension().is_some_and(|s| s == "lua"),
                    )
                    .replace("hypr/waybar/", "waybar/")
                    .replace("quickshell/waybar_calendar/", "waybar/calendar/")
                    .replace("import \"Lucide.js\"", "import \"lucide.js\"")
                    .replace("import \"LucidePaths.js\"", "import \"lucidepaths.js\"")
                    .replace(home.to_str().ok_or("Non-UTF8 home")?, "@@DOTFILES_HOME@@"),
                )?;
            } else {
                fs::write(&target, bytes)?;
            }
            fs::set_permissions(&target, fs::Permissions::from_mode(mode(source)?))?;
        }
        files.push(Entry::from_file(output, &target)?);
    }
    // These bundled files need not be active in the captured desktop. Prefer
    // the repository copy and only recover an exact match from a prior install.
    for entry in &old.files {
        let path = Path::new(&entry.path);
        if mapped_paths.contains(path)
            || !(path.starts_with("assets/wallpapers")
                || entry.path == ".config/modprobe/usb-audio.conf")
        {
            continue;
        }
        let Some(expected) = &entry.sha256 else {
            continue;
        };
        let target = output.join(path);
        if !exists(&target) {
            let source = home.join(installation_path(path));
            check_parents(home, &source)?;
            if is_link(&source) || !source.is_file() || hash(&source)? != *expected {
                continue;
            }
            mkdir(target.parent().unwrap())?;
            fs::copy(&source, &target)?;
        }
        if !is_link(&target) && target.is_file() {
            files.push(Entry::from_file(output, &target)?);
        }
    }
    // Keep repository order across local path mappings. Append new entries stably.
    let order: HashMap<_, _> = old
        .files
        .iter()
        .enumerate()
        .map(|(index, entry)| (entry.path.as_str(), index))
        .collect();
    files.sort_by_key(|entry| {
        order
            .get(entry.path.as_str())
            .copied()
            .unwrap_or(usize::MAX)
    });
    let paths: HashSet<_> = files.iter().map(|e| e.path.as_str()).collect();
    for entry in old.files {
        let stale = output.join(&entry.path);
        if !paths.contains(entry.path.as_str()) && (stale.is_file() || is_link(&stale)) {
            fs::remove_file(stale)?;
        }
    }
    println!(
        "Captured {} files and links into {}",
        files.len(),
        output.display()
    );
    write_json(&manifest_path, &Manifest { format: 1, files })
}
pub fn capture(args: &[String]) -> Result<()> {
    let mut source = home()?;
    let mut output = repo();
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        if ["--help", "-h"].contains(&flag.as_str()) {
            println!(
                "Usage: arch capture [--source-home PATH] [--output PATH]\nBack up active configuration into this repository; does not upgrade packages or push Git changes."
            );
            return Ok(());
        }
        if !["--source-home", "--output"].contains(&flag.as_str()) {
            return fail(format!("Unknown option: {flag}"));
        }
        let value = it
            .next()
            .filter(|s| !s.starts_with("--"))
            .ok_or(format!("Missing value for {flag}"))?;
        if flag == "--source-home" {
            source = absolute(value)?;
        } else {
            output = absolute(value)?;
        }
    }
    snapshot(&source.canonicalize()?, &output)
}
pub fn seal(repo: &Path) -> Result<()> {
    let manifest = repo.join("snapshot.json");
    let mut data: Manifest = read_json(&manifest)?;
    for entry in &mut data.files {
        valid_path(&entry.path)?;
        let p = repo.join(&entry.path);
        check_parents(repo, &p)?;
        if entry.link.is_some() {
            if !is_link(&p) || !p.canonicalize()?.starts_with(repo.canonicalize()?) {
                return fail(format!("Invalid symlink: {}", p.display()));
            }
        } else if is_link(&p) || !p.is_file() {
            return fail(format!("Expected regular file: {}", p.display()));
        }
        *entry = Entry::from_file(repo, &p)?;
    }
    write_json(&manifest, &data)
}
