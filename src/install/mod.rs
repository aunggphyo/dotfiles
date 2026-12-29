mod deploy;
mod docker_bridge;
mod merge;
mod packages;
mod sddm;
pub(crate) mod thunar;
pub(crate) mod update;

use crate::common::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::{self, IsTerminal, Write},
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
};

const CHOOSER_PATH: &str = ".local/lib/arch/chooser.so";
const CHOOSER_MODULE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/chooser.so"));

pub(crate) const RETIRED_LAUNCHERS: &[&str] = &[
    ".local/share/applications/io.github.arch.SystemMonitor.desktop",
    ".local/share/applications/io.github.arch.CleanupManager.desktop",
];
const RETIRED_POPUPS: &[&str] = &[
    ".config/quickshell/qs_hyprview/layouts/BandsLayout.qml",
    ".config/quickshell/qs_hyprview/layouts/ColumnarLayout.qml",
    ".config/quickshell/qs_hyprview/layouts/HeroLayout.qml",
    ".config/quickshell/qs_hyprview/layouts/JustifiedLayout.qml",
    ".config/quickshell/qs_hyprview/layouts/LayoutsManager.qml",
    ".config/quickshell/qs_hyprview/layouts/MasonryLayout.qml",
    ".config/quickshell/qs_hyprview/layouts/SatelliteLayout.qml",
    ".config/quickshell/qs_hyprview/layouts/SmartGridLayout.qml",
    ".config/quickshell/qs_hyprview/layouts/SpiralLayout.qml",
    ".config/quickshell/qs_hyprview/layouts/StarggeredLayout.qml",
    ".config/quickshell/qs_hyprview/layouts/VortexLayout.qml",
    ".config/quickshell/qs_hyprview/layouts/qmldir",
    ".config/quickshell/spotlight_menus/Cleanup.qml",
    ".config/quickshell/ssh_manager/shell.qml",
    ".config/hypr/rofi/config-ssh.rasi",
];
// Only remove the exact copies shipped by the previous terminal setup.
const RETIRED_TERMINAL_CONFIGS: &[(&str, &str)] = &[
    (
        ".config/fastfetch/config-pokemon.jsonc",
        "4395f4d6c0ca704da0d441d2cb09d94af69b8b620398265e266814e811124051",
    ),
];

const STATE_DIR: &str = ".local/state/arch";
const USB_AUDIO_CONFIG: &str = ".config/modprobe/usb-audio.conf";
const USB_AUDIO_DEST: &str = "/etc/modprobe.d/usb-audio.conf";

// Route early session messages to the same daemon Hyprland starts, even
// when another provider (e.g. Dunst) ships a system-wide activation file.
const NOTIFICATIONS_PATH: &str =
    ".local/share/dbus-1/services/org.freedesktop.Notifications.service";
const NOTIFICATIONS_SERVICE: &str = "[D-BUS Service]
Name=org.freedesktop.Notifications
SystemdService=arch-notify.service
Exec=/usr/bin/systemctl --user start arch-notify.service
";

const SECRETS_PATH: &str = ".local/share/dbus-1/services/org.freedesktop.secrets.service";
const SECRETS_SERVICE: &str = "[D-BUS Service]
Name=org.freedesktop.secrets
SystemdService=gnome-keyring-daemon.service
Exec=/usr/bin/gnome-keyring-daemon --start --foreground --components=secrets
";

pub fn entries(repo: &Path) -> Result<Vec<Entry>> {
    let data: Manifest = read_json(&repo.join("snapshot.json"))?;
    if data.format != 1 {
        return fail("Unsupported snapshot format");
    }
    let mut seen = HashSet::new();
    let mut destinations = HashSet::new();
    for item in &data.files {
        valid_path(&item.path)?;
        if !seen.insert(&item.path) {
            return fail(format!("Duplicate path: {}", item.path));
        }
        if !destinations.insert(installation_path(Path::new(&item.path))) {
            return fail(format!("Duplicate installation destination: {}", item.path));
        }
        let src = repo.join(&item.path);
        check_parents(repo, &src)?;
        if let Some(link) = &item.link {
            if !is_link(&src) || fs::read_link(&src)? != Path::new(link) {
                return fail(format!("Symlink changed: {}", item.path));
            }
            if !src.canonicalize()?.starts_with(repo.canonicalize()?) {
                return fail(format!("Invalid symlink target: {}", item.path));
            }
        } else if is_link(&src)
            || !src.is_file()
            || item.sha256.as_deref() != Some(&hash(&src)?)
            || item.mode.is_none_or(|m| m > 0o777)
        {
            return fail(format!(
                "File changed or invalid: {}; run arch snapshot after intentional edits",
                item.path
            ));
        }
    }
    Ok(data.files)
}
pub fn preflight(repo: &Path, target: &Path) -> Result<Vec<Entry>> {
    let files = entries(repo)?;
    for name in files
        .iter()
        .map(|e| installation_path(Path::new(&e.path)))
        .chain([
            Path::new(STATE_DIR).join("backups/.probe"),
            PathBuf::from(crate::desktop::INSTALL_PATH),
            PathBuf::from(SECRETS_PATH),
            PathBuf::from(NOTIFICATIONS_PATH),
            PathBuf::from(deploy::BASE),
        ])
        .chain(
            RETIRED_LAUNCHERS
                .iter()
                .chain(RETIRED_POPUPS)
                .map(PathBuf::from),
        )
    {
        let dest = target.join(name);
        check_parents(target, &dest)?;
        if dest.is_dir() && !is_link(&dest) {
            return fail(format!(
                "Expected file, found directory: {}",
                dest.display()
            ));
        }
    }
    Ok(files)
}
#[derive(Debug, Serialize, Deserialize)]
pub struct JournalEntry {
    pub path: String,
    pub existed: bool,
}
pub fn clean(args: &[String]) -> Result<()> {
    clean_artifacts(args, true)
}

pub(crate) fn clean_user_artifacts(args: &[String]) -> Result<()> {
    clean_artifacts(args, false)
}

fn clean_artifacts(args: &[String], include_system: bool) -> Result<()> {
    const HELP: &str = "Usage: arch clean-dev [--backups | --build] [--dry-run]

clean-dev                  Remove backups and Cargo build artifacts
├── --backups              Remove backups (state, calendar, shell, SDDM)
├── --build                Remove only Cargo build artifacts
└── --dry-run              Preview without deleting anything

Without a scope flag, both are removed. Installed binaries and configuration are kept.";
    let sddm_root = std::env::var_os("ARCH_SDDM_ROOT")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    if include_system && args == ["--sddm-backups"] {
        return sddm::clean_backups(&sddm_root, false);
    }
    let mut backups = false;
    let mut build = false;
    let mut preview = false;
    for arg in args {
        match arg.as_str() {
            "--backups" => backups = true,
            "--build" => build = true,
            "--dry-run" => preview = true,
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(());
            }
            _ => return fail(format!("Unknown cleanup option: {arg}\n{HELP}")),
        }
    }
    if !backups && !build {
        backups = true;
        build = true;
    }
    if backups {
        let target = home()?;
        let folder = target.join(STATE_DIR).join("backups");
        check_parents(&target, &folder.join(".probe"))?;
        if preview {
            println!("Would remove {} if present", folder.display());
        } else {
            match fs::remove_dir_all(&folder) {
                Ok(()) => println!("Deleted {}", folder.display()),
                Err(err) if err.kind() == io::ErrorKind::NotFound => (),
                Err(err) => return Err(err.into()),
            }
        }

        let config_root = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| target.join(".config"));
        if !include_system
            && config_root
                .components()
                .any(|part| part == std::path::Component::ParentDir)
        {
            return fail("Unsafe backup configuration path");
        }
        let calendar_dirs = [
            config_root.join("calendar-backups"),
            config_root.join("hypr/calendar-backups"),
        ];
        for calendar_backups in calendar_dirs {
            if !config_root.starts_with(&target) && !include_system {
                continue;
            }
            if config_root.starts_with(&target) {
                check_parents(&target, &calendar_backups.join(".probe"))?;
            }
            if preview {
                if exists(&calendar_backups) {
                    println!("Would remove {}", calendar_backups.display());
                }
            } else {
                match fs::remove_dir_all(&calendar_backups) {
                    Ok(()) => println!("Deleted {}", calendar_backups.display()),
                    Err(err) if err.kind() == io::ErrorKind::NotFound => (),
                    Err(err) => return Err(err.into()),
                }
            }
        }

        let mut rc_dirs = vec![target.clone()];
        if let Some(zdotdir) = std::env::var_os("ZDOTDIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.starts_with(&target) && p != &target)
            .filter(|p| {
                !p.components()
                    .any(|part| part == std::path::Component::ParentDir)
            })
        {
            rc_dirs.push(zdotdir);
        }
        let mut shell_backups = Vec::new();
        for dir in rc_dirs {
            if let Ok(entries) = fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    let is_shell_backup = name.starts_with(".zshrc.arch-backup.")
                        || name.starts_with(".bashrc.arch-backup.")
                        || name == ".zshrc.arch-theme-backup";
                    if is_shell_backup
                        && fs::symlink_metadata(&path)
                            .is_ok_and(|m| m.is_file() && !m.file_type().is_symlink())
                    {
                        check_parents(&target, &path)?;
                        shell_backups.push(path);
                    }
                }
            }
        }
        shell_backups.sort();
        for path in shell_backups {
            if preview {
                println!("Would remove {}", path.display());
            } else {
                fs::remove_file(&path)?;
                println!("Deleted {}", path.display());
            }
        }

        if include_system {
            sddm::clean_backups(&sddm_root, preview)?;
        }
    }
    if build {
        let project = repo();
        if preview {
            println!("Would run cargo clean in {}", project.display());
        } else {
            let status = Command::new("cargo")
                .arg("clean")
                .current_dir(&project)
                .status()?;
            if !status.success() {
                return fail(format!("cargo clean failed ({status})"));
            }
        }
    }
    Ok(())
}

pub fn rollback(target: &Path, backup: &Path, journal: &[JournalEntry]) -> Result<()> {
    for item in journal.iter().rev() {
        valid_path(&item.path)?;
        let dest = target.join(&item.path);
        if exists(&dest) {
            fs::remove_file(&dest)?;
        }
        if item.existed {
            let saved = backup.join(&item.path);
            mkdir(dest.parent().unwrap())?;
            if is_link(&saved) {
                symlink(fs::read_link(&saved)?, &dest)?;
            } else {
                copy(&saved, &dest)?;
            }
        }
    }
    Ok(())
}
#[cfg(test)]
pub fn install_force(repo: &Path, target: &Path) -> Result<Option<PathBuf>> {
    install_snapshot(repo, target, true, false, None, None, true)
}

#[cfg(test)]
pub fn install(repo: &Path, target: &Path, apply: bool, portable: bool) -> Result<Option<PathBuf>> {
    install_snapshot(repo, target, apply, portable, None, None, false)
}

// Run inside the installation journal: old files remain recoverable even when
// the new snapshot supplies replacements. Untracked local files are retained.
fn migrate_notifications(
    target: &Path,
    backup: &Path,
    journal: &mut Vec<JournalEntry>,
) -> Result<()> {
    let legacy = target.join(".config/nox/notifications");
    check_parents(target, &legacy.join(".probe"))?;
    let mut directories = HashSet::new();
    for source in walk(&legacy)? {
        check_parents(target, &source)?;
        let relative = source.strip_prefix(&legacy)?;
        let destination = target.join(".config/arch/notifications").join(relative);
        check_parents(target, &destination)?;
        if destination.is_dir() && !is_link(&destination) {
            return fail(format!(
                "Expected file, found directory: {}",
                destination.display()
            ));
        }
        if !exists(&destination) {
            journal.push(JournalEntry {
                path: destination
                    .strip_prefix(target)?
                    .to_str()
                    .ok_or("Non-UTF8 destination")?
                    .into(),
                existed: false,
            });
            mkdir(destination.parent().unwrap())?;
            if is_link(&source) {
                symlink(fs::read_link(&source)?, &destination)?;
            } else {
                copy(&source, &destination)?;
            }
        }
        let old_relative = source.strip_prefix(target)?;
        let saved = backup.join(old_relative);
        mkdir(saved.parent().unwrap())?;
        if is_link(&source) {
            symlink(fs::read_link(&source)?, &saved)?;
        } else {
            copy(&source, &saved)?;
        }
        journal.push(JournalEntry {
            path: old_relative.to_str().ok_or("Non-UTF8 legacy path")?.into(),
            existed: true,
        });
        fs::remove_file(&source)?;
        for parent in source.parent().unwrap().ancestors() {
            directories.insert(parent.to_owned());
            if parent == legacy {
                break;
            }
        }
    }
    let mut directories: Vec<_> = directories.into_iter().collect();
    directories.sort_by_key(|path| std::cmp::Reverse(path.components().count()));
    for dir in directories {
        // Nonempty directories are preserved, including unrelated user files.
        let _ = fs::remove_dir(dir);
    }
    let _ = fs::remove_dir(&legacy);
    let _ = fs::remove_dir(target.join(".config/nox"));
    Ok(())
}

fn install_snapshot(
    repo: &Path,
    target: &Path,
    apply: bool,
    portable: bool,
    desktop_binary: Option<&Path>,
    update: Option<&merge::Previous>,
    force: bool,
) -> Result<Option<PathBuf>> {
    let mut files = preflight(repo, target)?;
    // Quickshell reloads as files change. Publish the motion module and its
    // import links before updating any QML that imports them.
    files.sort_by_key(|item| {
        let path = Path::new(&item.path);
        if path.starts_with(".config/quickshell/shared/motion")
            || path == Path::new(".config/quickshell/shared/popup_motion.json")
        {
            0
        } else if path.file_name().is_some_and(|name| name == "motion")
            && item.link.is_some()
            && (path.starts_with(".config/quickshell")
                || path.starts_with(".config/waybar/calendar"))
        {
            1
        } else {
            2
        }
    });
    if desktop_binary.is_some() {
        for path in [crate::waybar::tooltips::INSTALL_PATH, CHOOSER_PATH] {
            let module = target.join(path);
            check_parents(target, &module)?;
            if module.is_dir() && !is_link(&module) {
                return fail(format!("GTK module destination is a directory: {path}"));
            }
        }
    }
    // Older snapshots already supply their own activation file.
    let revision = deploy::revision(repo);
    // Only the live home can rely on this machine's system activation files.
    let live = target == home()?;
    let dunst_routes_to_arch = live
        && fs::read_link(target.join(".config/systemd/user/dunst.service"))
            .is_ok_and(|link| link == Path::new("arch-notify.service"))
        && fs::read_to_string("/usr/share/dbus-1/services/org.knopwob.dunst.service")
            .is_ok_and(|s| s.lines().any(|line| line == "SystemdService=dunst.service"));
    let system_keyring = live
        && fs::read_to_string("/usr/share/dbus-1/services/org.freedesktop.secrets.service")
            .is_ok_and(|s| {
                s.lines()
                    .any(|line| line.starts_with("Exec=/usr/bin/gnome-keyring-daemon "))
            });
    let generate_notifications = desktop_binary.is_some()
        && !dunst_routes_to_arch
        && !files.iter().any(|item| item.path == NOTIFICATIONS_PATH);
    let generate_secrets = !system_keyring && !files.iter().any(|item| item.path == SECRETS_PATH);
    println!(
        "{}: {} files -> {}",
        if apply { "Install" } else { "Preview" },
        files.len()
            + 3 * usize::from(desktop_binary.is_some())
            + usize::from(generate_secrets)
            + usize::from(generate_notifications)
            + usize::from(revision.is_some()),
        target.display()
    );
    println!(
        "Monitor mode: {}",
        if portable {
            "automatic, preferred resolution, scale 1"
        } else {
            "saved per-output monitor settings"
        }
    );
    if files
        .iter()
        .any(|item| item.path.starts_with("assets/icons/"))
    {
        println!("Icons: assets/icons/ -> .config/arch/icons/");
    }
    if files
        .iter()
        .any(|item| item.path.starts_with(".config/arch/fonts/"))
    {
        println!("Fonts: .config/arch/fonts/ -> .local/share/fonts/");
    }
    use deploy::Change;

    let previous;
    let merge = if force {
        None
    } else if let Some(update) = update {
        Some(update)
    } else {
        previous = deploy::previous(repo, target, revision.is_some())?;
        Some(&previous)
    };
    let mut backup = None;
    let mut skipped = 0;
    let mut kept = 0;
    let mut changes = 0;
    let mut journal = vec![];
    let outcome = (|| -> Result<()> {
        enum Source<'a> {
            Snapshot(&'a Entry),
            Binary(&'a Path),
            GtkModule(&'static [u8]),
            RemoveRetiredFile,
            Activation(&'static str),
            Revision(&'a str),
        }
        // Old SSH popups linked shared Quickshell components into this directory.
        // Journal the links themselves and leave their targets and custom files alone.
        let popup = Path::new(".config/quickshell/ssh_manager");
        let mut retired_links = Vec::new();
        if target.join(popup).is_dir() {
            check_parents(target, &target.join(popup).join("shell.qml"))?;
            for entry in fs::read_dir(target.join(popup))? {
                let entry = entry?;
                let path = popup.join(entry.file_name());
                if entry.file_type()?.is_symlink()
                    && fs::read_link(entry.path())?
                        == Path::new("../shared").join(entry.file_name())
                    && !files.iter().any(|item| Path::new(&item.path) == path)
                {
                    retired_links.push((path, Source::RemoveRetiredFile));
                }
            }
        }
        let mut retired_terminal_configs = Vec::new();
        for &(path, shipped_hash) in RETIRED_TERMINAL_CONFIGS {
            let dest = target.join(path);
            if !files.iter().any(|entry| entry.path == path)
                && check_parents(target, &dest).is_ok()
                && !is_link(&dest)
                && dest.is_file()
                && hash(&dest)? == shipped_hash
            {
                retired_terminal_configs.push((PathBuf::from(path), Source::RemoveRetiredFile));
            }
        }
        let destinations = files
            .iter()
            .map(|item| {
                (
                    installation_path(Path::new(&item.path)),
                    Source::Snapshot(item),
                )
            })
            .chain(desktop_binary.map(|binary| {
                (
                    PathBuf::from(crate::desktop::INSTALL_PATH),
                    Source::Binary(binary),
                )
            }))
            .chain(desktop_binary.map(|_| {
                (
                    PathBuf::from(crate::waybar::tooltips::INSTALL_PATH),
                    Source::GtkModule(crate::waybar::tooltips::MODULE),
                )
            }))
            .chain(desktop_binary.map(|_| {
                (
                    PathBuf::from(CHOOSER_PATH),
                    Source::GtkModule(CHOOSER_MODULE),
                )
            }))
            .chain(
                RETIRED_LAUNCHERS
                    .iter()
                    .copied()
                    .filter(|_| desktop_binary.is_some())
                    .chain(RETIRED_POPUPS.iter().copied())
                    .filter(|path| !files.iter().any(|entry| entry.path == *path))
                    .filter(|path| exists(&target.join(path)))
                    .map(|path| (PathBuf::from(path), Source::RemoveRetiredFile)),
            )
            .chain(retired_links)
            .chain(retired_terminal_configs)
            .chain(generate_secrets.then(|| {
                (
                    PathBuf::from(SECRETS_PATH),
                    Source::Activation(SECRETS_SERVICE),
                )
            }))
            .chain(generate_notifications.then(|| {
                (
                    PathBuf::from(NOTIFICATIONS_PATH),
                    Source::Activation(NOTIFICATIONS_SERVICE),
                )
            }))
            .chain(
                revision
                    .as_deref()
                    .map(|id| (PathBuf::from(deploy::BASE), Source::Revision(id))),
            );
        let backup_dir = || -> Result<PathBuf> {
            let root = target.join(STATE_DIR).join("backups");
            mkdir(&root)?;
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_millis();
            Ok(tempfile::Builder::new()
                .prefix(&format!("{stamp}-"))
                .tempdir_in(root)?
                .keep())
        };
        for (destination_path, item) in destinations {
            let dest = target.join(&destination_path);
            let existed = exists(&dest);
            if existed && !is_link(&dest) && !dest.is_file() {
                return fail(format!("Expected regular file: {}", dest.display()));
            }
            let change = match item {
                Source::Snapshot(item) => deploy::snapshot(repo, target, item, portable, merge)?,
                Source::Binary(binary) => Change::binary(&dest, binary)?,
                Source::GtkModule(bytes) => Change::file(&dest, bytes, 0o644)?,
                Source::RemoveRetiredFile => Change::Remove,
                Source::Activation(service) if existed && !force => {
                    if !is_link(&dest) && fs::read(&dest)? == service.as_bytes() {
                        Change::Same
                    } else {
                        Change::Keep
                    }
                }
                Source::Activation(service) => Change::file(&dest, service.as_bytes(), 0o644)?,
                Source::Revision(id) => Change::file(&dest, id.as_bytes(), 0o600)?,
            };
            let action = match change {
                Change::Same => {
                    skipped += 1;
                    continue;
                }
                Change::Keep => {
                    kept += 1;
                    println!("Keep local: {}", destination_path.display());
                    continue;
                }
                Change::Remove => "Remove",
                _ if !existed => "Add",
                _ => "Update",
            };
            println!("{action}: {}", destination_path.display());
            changes += 1;
            if !apply {
                continue;
            }
            if backup.is_none() {
                backup = Some(backup_dir()?);
            }
            let backup = backup.as_ref().unwrap();
            if existed {
                let saved = backup.join(&destination_path);
                mkdir(saved.parent().unwrap())?;
                if is_link(&dest) {
                    symlink(fs::read_link(&dest)?, &saved)?;
                } else {
                    copy(&dest, &saved)?;
                }
            }
            journal.push(JournalEntry {
                path: destination_path
                    .to_str()
                    .ok_or("Non-UTF8 destination")?
                    .to_owned(),
                existed,
            });
            mkdir(dest.parent().unwrap())?;
            change.apply(&dest)?;
        }
        println!("Changes: {changes}, kept local: {kept}, unchanged: {skipped}");
        if !apply {
            println!(
                "No files changed. Add --apply to install; --portable-monitor for another machine."
            );
            return Ok(());
        }
        if files
            .iter()
            .any(|item| item.path.starts_with(".config/arch/notifications/"))
            && exists(&target.join(".config/nox/notifications"))
        {
            if backup.is_none() {
                backup = Some(backup_dir()?);
            }
            migrate_notifications(target, backup.as_ref().unwrap(), &mut journal)?;
        }
        if let Some(dir) = &backup {
            write_json(&dir.join("restore.json"), &journal)?;
        }
        Ok(())
    })();
    if let Err(error) = outcome {
        if let Some(dir) = &backup {
            rollback(target, dir, &journal)?;
        }
        return Err(error);
    }
    let Some(backup) = backup else {
        return Ok(None);
    };
    // The source font lives under .config; only an applied install places it in
    // the user's font directory. Do not touch font caches during previews or a
    // deployment to another home.
    if target == home()?
        && journal
            .iter()
            .any(|item| item.path.starts_with(".local/share/fonts/"))
        && which("fc-cache")
    {
        let status = Command::new("fc-cache")
            .arg(target.join(".local/share/fonts"))
            .status()?;
        if !status.success() {
            eprintln!("Font files installed; fc-cache returned {status}");
        }
    }
    println!("Backup: {}", backup.display());
    println!("Log out and select Hyprland to start the restored desktop.");
    Ok(Some(backup))
}

pub fn which(name: &str) -> bool {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).any(|dir| {
        fs::metadata(dir.join(name))
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}
pub trait System {
    fn which(&self, name: &str) -> bool;
    fn is_arch(&self) -> bool;
    fn is_root(&self) -> Result<bool>;
    fn run(&mut self, command: &str, args: &[String], cwd: Option<&Path>) -> Result<()>;
}
pub struct RealSystem;
impl System for RealSystem {
    fn which(&self, name: &str) -> bool {
        which(name)
    }
    fn is_arch(&self) -> bool {
        Path::new("/etc/arch-release").exists()
            || fs::read_to_string("/etc/os-release").is_ok_and(|release| is_arch_release(&release))
    }
    fn is_root(&self) -> Result<bool> {
        let out = Command::new("id").arg("-u").output()?;
        if !out.status.success() {
            return fail("Cannot determine current user");
        }
        Ok(String::from_utf8(out.stdout)?.trim() == "0")
    }
    fn run(&mut self, command: &str, args: &[String], cwd: Option<&Path>) -> Result<()> {
        let mut cmd = Command::new(command);
        cmd.args(args);
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        let status = cmd.status()?;
        if !status.success() {
            return fail(format!("{command} failed ({status})"));
        }
        Ok(())
    }
}

fn install_usb_audio_config(
    repo: &Path,
    apply: bool,
    force: bool,
    system: &mut impl System,
) -> Result<()> {
    let source = repo.join(USB_AUDIO_CONFIG);
    if !source.is_file() {
        return fail(format!("Missing system config: {}", source.display()));
    }
    let destination = Path::new(USB_AUDIO_DEST);
    let source_data = fs::read(&source)?;
    match fs::read(destination) {
        Ok(existing) if existing == source_data => {
            println!("USB audio module config: already installed");
            return Ok(());
        }
        Ok(_) if !force => {
            println!(
                "USB audio module config: keep existing {} (use --overwrite to replace)",
                destination.display()
            );
            return Ok(());
        }
        Ok(_) => println!("USB audio module config: update {}", destination.display()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            println!("USB audio module config: add {}", destination.display());
        }
        Err(error) => return Err(error.into()),
    }
    if !apply {
        println!("USB audio module config: preview only; apply with --apply");
        return Ok(());
    }
    system.run(
        "sudo",
        &strings(&[
            "install",
            "-Dm644",
            source.to_str().ok_or("Non-UTF8 USB audio config path")?,
            USB_AUDIO_DEST,
        ]),
        None,
    )
}

pub(crate) fn is_arch_release(release: &str) -> bool {
    let fields: std::collections::HashMap<_, _> = release
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key, value.trim_matches('"').trim_matches('\'')))
        .collect();
    fields.get("ID").is_some_and(|id| *id == "arch")
        || fields
            .get("ID_LIKE")
            .is_some_and(|ids| ids.split_whitespace().any(|id| id == "arch"))
}
const OH_MY_ZSH_REPO: &str = "https://github.com/ohmyzsh/ohmyzsh.git";

pub fn oh_my_zsh(target: &Path, apply: bool, sys: &mut impl System) -> Result<()> {
    let destination = target.join(".oh-my-zsh");
    check_parents(target, &destination)?;
    if exists(&destination) {
        if !destination.join("oh-my-zsh.sh").is_file() {
            return fail(format!(
                "{} exists but is not an Oh My Zsh installation; move it aside before retrying",
                destination.display()
            ));
        }
        println!("Using existing Oh My Zsh: {}", destination.display());
        return Ok(());
    }
    println!(
        "Oh My Zsh source: {OH_MY_ZSH_REPO} -> {}",
        destination.display()
    );
    if !apply {
        return Ok(());
    }
    if !sys.which("git") {
        return fail("Oh My Zsh requires git; install packages first.");
    }
    mkdir(target)?;
    let staging = tempfile::Builder::new()
        .prefix(".arch-oh-my-zsh-")
        .tempdir_in(target)?;
    let checkout = staging.path().join("checkout");
    sys.run(
        "git",
        &strings(&[
            "clone",
            "--depth",
            "1",
            OH_MY_ZSH_REPO,
            checkout.to_str().ok_or("Non-UTF8 Oh My Zsh path")?,
        ]),
        None,
    )?;
    if !checkout.join("oh-my-zsh.sh").is_file() {
        return fail("Oh My Zsh checkout is missing oh-my-zsh.sh");
    }
    fs::rename(checkout, destination)?;
    Ok(())
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|s| (*s).into()).collect()
}
pub fn packages(apply: bool, helper: &str, build_home: &Path, sys: &mut impl System) -> Result<()> {
    if !["yay", "paru"].contains(&helper) {
        return fail("Choose yay or paru");
    }
    let mut official = strings(packages::OFFICIAL);
    let aur = strings(packages::AUR);
    let bootstrap = !aur.is_empty() && helper == "yay" && !sys.which("yay");
    println!(
        "Packages\n├── Pacman settings\n│   ├── ParallelDownloads = 10\n│   └── Seed mirrorlist if unconfigured"
    );
    for (label, items, last_group) in [
        ("Official packages", &official, false),
        ("AUR packages", &aur, true),
    ] {
        let branch = if last_group { "└──" } else { "├──" };
        let indent = if last_group { "    " } else { "│   " };
        println!("{branch} {label} ({})", items.len());
        for (index, name) in items.iter().enumerate() {
            let branch = if index + 1 == items.len() {
                "└──"
            } else {
                "├──"
            };
            println!("{indent}{branch} {name}");
        }
    }
    if !aur.is_empty() {
        println!(
            "AUR helper: {helper} ({})",
            if bootstrap {
                "will install from AUR"
            } else {
                "use existing installation"
            }
        );
    }
    if bootstrap {
        for p in ["git", "base-devel"] {
            if !official.iter().any(|s| s == p) {
                official.push(p.into());
            }
        }
        println!(
            "Yay bootstrap: install git/base-devel, clone https://aur.archlinux.org/yay.git, run makepkg -si as your user."
        );
    }
    if !apply {
        return Ok(());
    }
    if !sys.is_arch() {
        return fail("Package installation requires Arch Linux.");
    }
    if sys.is_root()? {
        return fail("Run the installer as your normal user.");
    }
    if !aur.is_empty() && helper == "paru" && !sys.which("paru") {
        return fail("Install paru first, or use yay for automatic installation.");
    }
    sys.run(
        "sudo",
        &strings(&[
            std::env::current_exe()?
                .to_str()
                .ok_or("Non-UTF8 executable path")?,
            "mirrors",
            "--install",
        ]),
        Some(&repo()),
    )?;
    let mut args = strings(&["pacman", "-Syu", "--needed"]);
    args.extend(official);
    sys.run("sudo", &args, None)?;
    if bootstrap {
        {
            let folder = tempfile::Builder::new()
                .prefix(".arch-yay-")
                .tempdir_in(build_home)?;
            let checkout = folder.path().join("yay");
            sys.run(
                "git",
                &strings(&[
                    "clone",
                    "https://aur.archlinux.org/yay.git",
                    checkout.to_str().ok_or("Non-UTF8 build path")?,
                ]),
                None,
            )?;
            sys.run("makepkg", &strings(&["-si"]), Some(&checkout))?;
        }
        if !sys.which("yay") {
            return fail("Yay is still missing from PATH after installation.");
        }
    }
    if !aur.is_empty() {
        let mut args = strings(&["-S", "--needed"]);
        args.extend(aur);
        sys.run(helper, &args, None)?;
    }
    // These are the system network services used by the installed tray and
    // desktop. Enabling them here avoids requiring a separate manual step.
    sys.run(
        "sudo",
        &strings(&[
            "systemctl",
            "enable",
            "--now",
            "NetworkManager.service",
            "bluetooth.service",
        ]),
        None,
    )?;
    Ok(())
}

pub(crate) fn activate_desktop(
    apply: bool,
    current_home: bool,
    active_session: bool,
    installed_arch: &Path,
    system: &mut impl System,
) -> Result<()> {
    if !apply || !current_home || !active_session {
        return Ok(());
    }
    let arch = installed_arch.to_str().ok_or("Non-UTF8 CLI path")?;
    // exec_once startup entries do not run again on a Hyprland reload.
    // Reload units and replace the daemon so an upgraded CLI also exposes its
    // new D-Bus methods before the updated Waybar modules start using them.
    for (stage, command, args) in [
        (
            "user service reload",
            "systemctl",
            strings(&["--user", "daemon-reload"]),
        ),
        (
            "session environment import",
            "systemctl",
            strings(&[
                "--user",
                "import-environment",
                "WAYLAND_DISPLAY",
                "HYPRLAND_INSTANCE_SIGNATURE",
                "XDG_CURRENT_DESKTOP",
            ]),
        ),
        (
            "notification service enable",
            "systemctl",
            strings(&["--user", "enable", "arch-notify.service"]),
        ),
        (
            "notification service restart",
            "systemctl",
            strings(&["--user", "restart", "arch-notify.service"]),
        ),
        ("Hyprland reload", "hyprctl", strings(&["reload"])),
        (
            "Waybar restart",
            arch,
            strings(&["waybarstartup", "--restart"]),
        ),
    ] {
        system
            .run(command, &args, None)
            .map_err(|error| format!("Configuration was installed, but {stage} failed: {error}"))?;
    }
    println!("Hyprland, notification service and Waybar updated.");
    Ok(())
}

#[derive(Default, Debug)]
pub struct Options {
    pub apply: bool,
    pub dry_run: bool,
    pub packages: bool,
    pub packages_only: bool,
    pub config_only: bool,
    pub portable: bool,
    pub force: bool,
    pub skip_mirrors: bool,
    pub interactive: bool,
    pub help: bool,
    pub helper: String,
    pub target: PathBuf,
}
pub fn parse(args: &[String]) -> Result<Options> {
    let mut opt = Options {
        helper: "yay".into(),
        target: home()?,
        ..Default::default()
    };
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--apply" => opt.apply = true,
            "--dry-run" => opt.dry_run = true,
            "--packages" => {
                opt.packages = true;
                opt.packages_only = true;
            }
            "--config" => opt.config_only = true,
            "--portable-monitor" => opt.portable = true,
            "--overwrite" | "--force" => opt.force = true,
            "--skip-mirrors" => opt.skip_mirrors = true,
            "--interactive" => opt.interactive = true,
            "--help" | "-h" => opt.help = true,
            "--target-home" | "--aur-helper" => {
                let value = it
                    .next()
                    .filter(|s| !s.starts_with("--"))
                    .ok_or(format!("Missing value for {flag}"))?;
                if flag == "--target-home" {
                    opt.target = absolute(value)?;
                } else {
                    opt.helper = value.clone();
                }
            }
            _ => return fail(format!("Unknown option: {flag}")),
        }
    }
    if !["yay", "paru"].contains(&opt.helper.as_str()) {
        return fail("Choose yay or paru.");
    }
    if opt.force && opt.packages_only {
        return fail("--overwrite and --force apply only to configuration");
    }
    if opt.config_only && opt.packages {
        return fail("--config cannot be combined with package installation flags");
    }
    if opt.interactive && (opt.apply || opt.dry_run || opt.packages || opt.config_only) {
        return fail("--interactive cannot be combined with action flags");
    }
    Ok(opt)
}
pub fn ask(prompt: &str) -> Result<String> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut text = String::new();
    if io::stdin().read_line(&mut text)? == 0 {
        return fail("Cancelled: input closed. No changes made.");
    }
    Ok(text.trim().to_owned())
}
pub fn interactive(opt: &mut Options, mut ask: impl FnMut(&str) -> Result<String>) -> Result<bool> {
    println!(
        "\nArch — Arch / Hyprland installer\n  1. Preview required packages and configuration (default)\n  2. Install the full desktop (packages, icons and configuration)\n  3. Install required packages only\n  4. Install configuration only\n  q. Quit"
    );
    let choice = ask("Choose [1]: ")?.to_lowercase();
    let choice = if choice.is_empty() {
        "1"
    } else {
        choice.as_str()
    };
    if choice == "q" {
        return Ok(false);
    }
    if !["1", "2", "3", "4"].contains(&choice) {
        return fail("Choose 1, 2, 3, 4 or q.");
    }
    opt.packages = ["1", "2", "3"].contains(&choice);
    opt.packages_only = choice == "3";
    opt.config_only = choice == "4";
    opt.apply = choice != "1";
    if !opt.packages_only {
        opt.portable = ask("Use automatic monitor settings for another machine? [y/N]: ")?
            .eq_ignore_ascii_case("y");
    }
    if opt.packages && opt.apply {
        let value = ask(&format!(
            "AUR helper (yay/paru; yay installs automatically if missing) [{}]: ",
            opt.helper
        ))?;
        if !value.is_empty() {
            opt.helper = value;
        }
        if !["yay", "paru"].contains(&opt.helper.as_str()) {
            return fail("Choose yay or paru.");
        }
    }
    if opt.apply && opt.packages && !opt.packages_only && !opt.skip_mirrors {
        opt.skip_mirrors =
            ask("Skip the Reflector mirror refresh? [y/N]: ")?.eq_ignore_ascii_case("y");
    }
    if opt.apply {
        println!("Target home: {}", opt.target.display());
        if !opt.packages_only {
            println!("Existing configuration files will be backed up.");
        }
        if opt.packages {
            println!("Package installation affects this system.");
        }
        if !ask("Proceed? [y/N]: ")?.eq_ignore_ascii_case("y") {
            return Ok(false);
        }
    }
    Ok(true)
}
pub fn main(args: &[String]) -> Result<()> {
    run_install(args, None)
}

pub(crate) fn apply_update(base: &str, refresh_mirrors: bool) -> Result<()> {
    let previous = merge::Previous::load(&repo(), base)?;
    let mut args = vec!["--apply".into()];
    if !refresh_mirrors {
        args.push("--skip-mirrors".into());
    }
    run_install(&args, Some(&previous))
}

fn run_install(args: &[String], update: Option<&merge::Previous>) -> Result<()> {
    if args.first().is_some_and(|arg| arg == "sddm") {
        return sddm::main(&args[1..]);
    }
    let mut component = None;
    let mut options = Vec::new();
    for arg in args {
        if matches!(
            arg.as_str(),
            "--sddm" | "--binary" | "--calendar" | "--docker-bridge"
        ) {
            if component.replace(arg.as_str()).is_some() {
                return fail(
                    "Choose one install component: --sddm, --binary, --calendar, or --docker-bridge",
                );
            }
        } else {
            options.push(arg.clone());
        }
    }
    match component {
        Some("--sddm") => return sddm::main(&options),
        Some("--binary") => return crate::cli::toolkit::install_binary(&options),
        Some("--calendar") => return crate::waybar::calendar::install(&options),
        Some("--docker-bridge") => return docker_bridge::main(&options),
        _ => (),
    }
    let mut opt = parse(args)?;
    if opt.help {
        println!(
            "Usage: arch install [component] [options]

install
├── --sddm                  Install and select the SDDM theme (requests sudo)
│   ├── --dry-run           Preview without changes
│   ├── --install-only      Copy theme without selecting it
│   └── --source DIR        Use a local theme directory
├── --binary                Preview CLI installation to ~/.local/bin/arch
│   └── --apply             Install the binary with backup
├── --docker-bridge         Preview automatic Docker bridge management
│   └── --apply             Install the system service with sudo
├── --calendar              Install calendar integration
│   └── --config-dir DIR    Use a different config directory
└── Desktop installation (default)
    ├── --interactive       Open the installer menu
    ├── --dry-run           Preview packages and configuration
    ├── --apply             Apply installation with backups
    ├── --config            Deploy configuration and CLI only
    ├── --overwrite         Replace existing files and the USB audio module config
    ├── --force             Alias for --overwrite
    ├── --packages          Install packages only
    ├── --skip-mirrors      Skip the Reflector mirror refresh
    ├── --aur-helper NAME   yay or paru
    ├── --target-home DIR   Deploy into another home
    └── --portable-monitor  Use automatic monitor settings

Examples:
  arch install --sddm
  arch install --binary --apply
  arch install --config --dry-run
  arch install --config --apply --overwrite"
        );
        return Ok(());
    }
    if opt.interactive || (args.is_empty() && io::stdin().is_terminal()) {
        if !io::stdin().is_terminal() {
            return fail("Interactive mode needs a terminal; use --dry-run or --apply instead.");
        }
        if !interactive(&mut opt, ask)? {
            println!("Cancelled. No changes made.");
            return Ok(());
        }
    }
    let repo = repo().canonicalize()?;
    let target = absolute(opt.target.to_str().ok_or("Non-UTF8 home")?)?;
    if target == Path::new("/")
        || repo.starts_with(target.join(".config"))
        || target.starts_with(&repo)
    {
        return fail("Unsafe target home");
    }
    let apply = opt.apply && !opt.dry_run;
    if update.is_some() {
        // Validate before package changes or activation.
        crate::snapshot::validation::check(&repo)?;
    } else {
        entries(&repo)?;
    }
    if !opt.packages_only {
        preflight(&repo, &target)?;
        if !opt.config_only {
            oh_my_zsh(&target, false, &mut RealSystem)?;
        }
    }
    if !opt.config_only && (opt.packages || apply || opt.dry_run) {
        if apply && target != home()?.canonicalize()? {
            return fail("Package installation cannot target a different home.");
        }
        packages(apply, &opt.helper, &home()?, &mut RealSystem)?;
        if !opt.packages_only && !opt.skip_mirrors {
            println!("Refresh the Pacman mirrorlist with Reflector.");
            if apply {
                RealSystem.run(
                    "sudo",
                    &strings(&[
                        std::env::current_exe()?
                            .to_str()
                            .ok_or("Non-UTF8 executable path")?,
                        "mirrors",
                        "--update",
                    ]),
                    Some(&repo),
                )?;
            }
        }
    }
    if !opt.packages_only {
        if update.is_none() {
            crate::snapshot::validation::check(&repo)?;
        }
        let current_home = target == home()?.canonicalize()?;
        if apply
            && current_home
            && !Path::new("/usr/share/icons/WhiteSur-dark/index.theme").is_file()
        {
            return fail("Install whitesur-icon-theme before applying the GTK configuration.");
        }
        if !opt.config_only && apply {
            oh_my_zsh(&target, true, &mut RealSystem)?;
        }
        let mut theme_args = Vec::new();
        if !current_home {
            check_parents(
                &target,
                &target.join(".local/share/icons/WhiteSur-dark-color/index.theme"),
            )?;
            theme_args.extend(strings(&[
                "--files-only",
                target.to_str().ok_or("Non-UTF8 home")?,
            ]));
        }
        let executable = std::env::current_exe()?;
        install_snapshot(
            &repo,
            &target,
            apply,
            opt.portable,
            Some(&executable),
            update,
            opt.force,
        )?;
        if current_home {
            install_usb_audio_config(&repo, apply, opt.force, &mut RealSystem)?;
        }
        if current_home && apply {
            // The palette can be locally generated and kept by the merge.
            // Refresh its background tokens before the new Waybar CSS loads.
            crate::desktop::sync_glass(&target.join(".config"))?;
        }
        // Apply the desktop immediately; optional integrations below may fail.
        activate_desktop(
            apply,
            current_home,
            std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|id| !id.is_empty()),
            &target.join(crate::desktop::INSTALL_PATH),
            &mut RealSystem,
        )?;
        println!("Install WhiteSur color icons for {}.", target.display());
        if apply {
            crate::workflows::system::whitesur(&theme_args)?;
        }
        if apply && current_home {
            let thunar = ".config/xfce4/xfconf/xfce-perchannel-xml/thunar.xml";
            if repo.join(thunar).is_file() && !is_link(&target.join(thunar)) {
                thunar::apply(&target.join(thunar), &mut RealSystem)?;
            }
        }
    }
    Ok(())
}
