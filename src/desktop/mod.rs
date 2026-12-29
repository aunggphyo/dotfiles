mod apps;
mod popup_theme;
pub(crate) use popup_theme::{rofi_theme, sync_appearance, theme as popup_palette};
mod window_order;
mod workspace;

use crate::common::{Result, fail};
use crate::waybar::{audio, weather};
use std::{
    fs,
    io::{self, Write},
    path::Path,
};

pub const INSTALL_PATH: &str = ".local/bin/arch";

pub const HELP_TREE: &str = "├── launcher-apps\tList launcher apps as JSON
├── rofi-apps\tList and launch apps in Rofi
├── launch-app ID\tLaunch an app by its desktop ID
├── desktop-apps CATEGORY TERMINAL\tList launch commands for a category
├── workspace-layout PATH WORKSPACE MONITOR LAYOUT\tSave a workspace layout
├── overview-snapshot\tPrint open windows and monitors as JSON
├── popup-theme\tPrint the current popup theme
├── wallpaper-list DIR MAP\tList wallpapers and map labels to paths
├── render-background SOURCE DEST RADIUS THEME OVERLAY\tRender a PNG
├── url-encode VALUE\tPercent-encode a URL component
├── weather\tPrint cached weather as Waybar JSON
└── audio-visualizer\tPrint audio levels for Waybar";

pub fn main(args: &[String]) -> Result<()> {
    match args {
        [] => {
            println!(
                "Usage: arch desktop <command> [arguments]\n\ndesktop\n{}",
                crate::common::align_help(HELP_TREE)
            );
            Ok(())
        }
        [flag] if flag == "--help" || flag == "-h" => main(&[]),
        [command, rest @ ..] if command == "popup-theme" => popup_theme::main(rest),
        [command] if command == "overview-snapshot" => {
            let mut clients = crate::workflows::hypr(&["clients"])?;
            if let Some(clients) = clients.as_array_mut() {
                clients.sort_by_cached_key(|client| {
                    window_order::WindowOrder::new(
                        client["workspace"]["id"].as_i64().unwrap_or(0),
                        client["at"][0].as_i64().unwrap_or(0),
                        client["at"][1].as_i64().unwrap_or(0),
                        client["stableId"].as_str().unwrap_or(""),
                        client["address"].as_str().unwrap_or(""),
                    )
                });
            }
            println!(
                "{}",
                serde_json::json!({"clients": clients, "monitors": crate::workflows::hypr(&["monitors"])?})
            );
            Ok(())
        }
        [command] if command == "rofi-apps" => apps::rofi(),
        [command] if command == "launcher-apps" => apps::launcher_list(),
        [command, flag] if command == "launcher-apps" && flag == "--watch" => {
            apps::watch_launcher(false)
        }
        [command, watch, search]
            if command == "launcher-apps" && watch == "--watch" && search == "--search" =>
        {
            apps::watch_launcher(true)
        }
        [command, id] if command == "launch-app" => apps::launch(id),
        [command, category, terminal] if command == "desktop-apps" => {
            apps::by_category(category, terminal)
        }
        [command, path, workspace, monitor, layout] if command == "workspace-layout" => {
            workspace::update(Path::new(path), workspace, monitor, layout)
        }
        [command, source, dest, radius, theme, overlay] if command == "render-background" => {
            render_background(source, dest, radius.parse()?, theme, overlay)
        }
        [command, dir, map] if command == "wallpaper-list" => {
            wallpaper_list(Path::new(dir), Path::new(map))
        }
        [command, value] if command == "url-encode" => {
            println!("{}", urlencoding::encode(value));
            Ok(())
        }
        [command] if command == "weather" => weather::main(),
        [command] if command == "audio-visualizer" => audio::main(),
        [command, profile] if command == "notify-power-profile" => {
            crate::workflows::runtime::notify_transient("Power mode", profile);
            Ok(())
        }
        _ => fail("Invalid desktop helper command or arguments"),
    }
}

fn render_background(
    source: &str,
    dest: &str,
    radius: u32,
    theme: &str,
    overlay: &str,
) -> Result<()> {
    let mut command = std::process::Command::new("magick");
    command
        .arg(source)
        .args(["-filter", "Lanczos", "-resize", "1920x1080!"]);
    if radius > 0 {
        command.args(["-blur", &format!("0x{radius}")]);
    }
    if theme == "fuji" && Path::new(overlay).is_file() {
        command
            .arg(overlay)
            .args(["-compose", "Over", "-composite"]);
    }
    if !command
        .args(["-alpha", "off", &format!("PNG:{dest}")])
        .status()?
        .success()
    {
        return fail("ImageMagick could not render the background");
    }
    Ok(())
}

fn wallpaper_list(dir: &Path, map: &Path) -> Result<()> {
    use std::collections::HashSet;
    let mut seen = HashSet::new();
    let mut map = io::BufWriter::new(fs::File::create(map)?);
    let mut out = io::BufWriter::new(io::stdout().lock());
    let mut pending = vec![dir.to_owned()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<_> = entries.filter_map(std::result::Result::ok).collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                pending.push(path);
                continue;
            }
            let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
            if !["jpg", "jpeg", "png", "webp", "bmp", "tiff"]
                .iter()
                .any(|kind| ext.eq_ignore_ascii_case(kind))
            {
                continue;
            }
            let full = path.to_string_lossy();
            if full.contains(['\n', '\r', '\t', '\x1f']) {
                continue;
            }
            let base = path.file_stem().unwrap_or_default().to_string_lossy();
            let folder = dir.file_name().unwrap_or_default().to_string_lossy();
            let mut label = base.to_string();
            if seen.contains(&label) {
                label = format!("{base} ({folder})");
            }
            let mut index = 2;
            while !seen.insert(label.clone()) {
                label = format!("{base} ({folder}) [{index}]");
                index += 1;
            }
            writeln!(map, "{label}\t{full}")?;
            writeln!(out, "{label}\0icon\x1f{full}")?;
        }
    }
    map.flush()?;
    out.flush()?;
    Ok(())
}

pub fn category_commands(
    category: &str,
    terminal: &str,
) -> Result<std::collections::BTreeSet<String>> {
    apps::category_commands(category, terminal)
}
