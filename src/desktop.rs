mod apps;
mod audio;
mod network;
mod weather;
mod workspace;

use crate::common::{Result, fail};
use std::{
    fs,
    io::{self, Write},
    path::Path,
};

pub const INSTALL_PATH: &str = ".local/bin/dotfiles-desktop";

pub fn main(args: &[String]) -> Result<()> {
    match args {
        [command] if command == "rofi-apps" => apps::rofi(),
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
        [command] if command == "network-speed" => network::main(),
        [command] if command == "audio-visualizer" => audio::main(),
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

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    if let Ok(meta) = fs::metadata(path) {
        file.as_file().set_permissions(meta.permissions())?;
    }
    file.write_all(bytes)?;
    file.persist(path)?;
    Ok(())
}

fn escape_markup(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
