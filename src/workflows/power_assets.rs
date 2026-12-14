//! Private GTK resources for wlogout. Build off the launch path, using the
//! original PNGs and live popup palette. A missing cache uses stock wlogout.
use super::runtime::{cache, config, env_path};
use crate::common::{Result, fail, home, write_atomic};
use gio::prelude::{FileExt, SettingsExt};
use std::{
    env, fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::Command,
};

const ICONS: [&str; 6] = [
    "lock",
    "shutdown",
    "suspend",
    "reboot",
    "logout",
    "hibernate",
];
const THEME: &str = "ArchPower";

fn fresh(source: &Path, root: &Path) -> bool {
    let Ok(stamp) = root.join("style.css").metadata().and_then(|m| m.modified()) else {
        return false;
    };
    root.join("icons/hicolor/icon-theme.cache").is_file()
        && root.join("themes/ArchPower/gtk-3.0/gtk.css").is_file()
        && source.join("popup.css").is_file()
        && source
            .join("style.css")
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t <= stamp)
        && ICONS.iter().all(|name| {
            source
                .join(format!("icons/solid-{name}.png"))
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| t <= stamp)
        })
}

// A service-launched Waybar may lack the compositor's XCURSOR_THEME.
// In that case use the same desktop setting GTK reads on Wayland.
fn cursor_theme() -> Option<PathBuf> {
    let theme = env_path("XCURSOR_THEME").or_else(|| {
        let schema =
            gio::SettingsSchemaSource::default()?.lookup("org.gnome.desktop.interface", true)?;
        if !schema.has_key("cursor-theme") {
            return None;
        }
        let settings = gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, None);
        Some(PathBuf::from(settings.string("cursor-theme").as_str()))
    })?;
    (theme.components().count() == 1 && theme.file_name().is_some()).then_some(theme)
}

// Wayland loads every cursor in the theme, including all the animated cursors.
// wlogout only requests the normal pointer and hand. Link the installed files.
fn cursor_dir(theme: &Path) -> Option<PathBuf> {
    let home = home().ok()?;
    let roots = match env::var_os("XCURSOR_PATH") {
        Some(paths) => env::split_paths(&paths).collect(),
        None => vec![
            home.join(".icons"),
            home.join(".local/share/icons"),
            "/usr/share/icons".into(),
        ],
    };
    roots
        .into_iter()
        .map(|p| p.join(theme).join("cursors"))
        .find(|p| p.join("left_ptr").is_file())
}

pub(super) fn prepare() -> Result<()> {
    let source = config()?.join("wlogout");
    let root = cache()?.join("arch/wlogout-v1");
    if let Some(theme) = cursor_theme()
        && let Some(dir) = cursor_dir(&theme)
    {
        let cursors = root.join("pointer").join(theme).join("cursors");
        fs::create_dir_all(&cursors)?;
        for name in ["left_ptr", "default", "hand2", "pointer"] {
            let path = cursors.join(name);
            if dir.join(name).is_file() && !path.exists() {
                symlink(dir.join(name), path)?;
            }
        }
    }
    if fresh(&source, &root) {
        return Ok(());
    }
    let mut css = fs::read_to_string(source.join("style.css"))?;
    if css != include_str!("../../.config/wlogout/style.css") {
        return Ok(()); // Leave custom themes and their relative URLs alone.
    }
    let popup = gio::File::for_path(source.join("popup.css"));
    css = css.replace("url(\"popup.css\")", &format!("url(\"{}\")", popup.uri()));
    let theme = root.join("icons/hicolor");
    let apps = theme.join("512x512/apps");
    fs::create_dir_all(&apps)?;
    for name in ICONS {
        let file = format!("solid-{name}.png");
        let link = apps.join(format!("arch-power-{name}.png"));
        let target = source.join("icons").join(&file);
        if fs::read_link(&link).ok().as_ref() != Some(&target) {
            if link.is_symlink() {
                fs::remove_file(&link)?;
            }
            symlink(target, link)?;
        }
        css = css.replace(
            &format!("url(\"icons/{file}\")"),
            &format!("-gtk-icontheme(\"arch-power-{name}\")"),
        );
    }
    // -t lets GTK use the standard hicolor index, including scaled directories.
    // Only our six images live in this private, memory-mapped cache.
    if !Command::new("gtk-update-icon-cache")
        .args(["-q", "-t", "-f", "--include-image-data"])
        .arg(&theme)
        .status()?
        .success()
    {
        return fail("Could not cache power icons");
    }
    // The menu already defines all its chrome. Avoid parsing the full desktop
    // widget theme before GTK loads the menu's own stylesheet.
    write_atomic(
        &root.join(format!("themes/{THEME}/gtk-3.0/gtk.css")),
        b"* { padding: 0; margin: 0; }\n",
    )?;
    write_atomic(&root.join("style.css"), css.as_bytes())
}

pub(super) fn configure(command: &mut Command, source: &Path) -> PathBuf {
    let Ok(root) = cache().map(|p| p.join("arch/wlogout-v1")) else {
        return source.join("style.css");
    };
    if !fresh(source, &root) {
        return source.join("style.css");
    }
    let dirs = env::var_os("XDG_DATA_DIRS")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let Ok(dirs) = env::join_paths(std::iter::once(root.clone()).chain(env::split_paths(&dirs)))
    else {
        return source.join("style.css");
    };
    command.env("XDG_DATA_DIRS", dirs).env("GTK_THEME", THEME);
    let pointer = root.join("pointer");
    if let Some(theme) = cursor_theme()
        && let Some(dir) = cursor_dir(&theme)
        && fs::read_link(pointer.join(theme).join("cursors/left_ptr")).ok()
            == Some(dir.join("left_ptr"))
    {
        command.env("XCURSOR_PATH", pointer);
    }
    root.join("style.css")
}
