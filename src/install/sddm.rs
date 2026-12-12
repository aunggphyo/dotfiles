//! Install the bundled Qt 6 greeter without a shell backend.
use crate::common::{Result, check_parents, fail, repo, walk};
use std::{fs, io::Write, os::unix::fs::PermissionsExt, path::Path, process::Command};

const THEME: &str = "eclipse-mountain";
const HELP: &str = "Usage: arch install --sddm [--dry-run] [--install-only] [--source THEME_DIR]
Installs the bundled theme and selects it for the next SDDM start.
Requests sudo when needed. --install-only leaves the selected theme unchanged.
Existing theme and configuration files are backed up; SDDM is not restarted.";

pub fn main(args: &[String]) -> Result<()> {
    let mut preview = false;
    let mut select = true;
    let mut source = repo().join(".config/sddm/theme");
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(());
            }
            "--dry-run" => preview = true,
            "--install-only" => select = false,
            "--source" => source = args.next().ok_or("Missing theme source directory")?.into(),
            _ => return fail(format!("Unknown SDDM install option: {arg}\n{HELP}")),
        }
    }
    let source = source.canonicalize()?;
    validate(&source)?;
    if preview {
        println!(
            "Would install {} to /usr/share/sddm/themes/{THEME}",
            source.display()
        );
        if select {
            println!("Would back up and update /etc/sddm.conf to select {THEME}");
        }
        return Ok(());
    }
    let uid = Command::new("id").arg("-u").output()?;
    if !uid.status.success() {
        return fail("Cannot determine effective user ID");
    }
    if uid.stdout != b"0\n" {
        let mut command = Command::new("sudo");
        command
            .arg(std::env::current_exe()?)
            .args(["install", "--sddm", "--source"])
            .arg(&source);
        if !select {
            command.arg("--install-only");
        }
        if !command.status()?.success() {
            return fail("SDDM theme installation failed");
        }
        return Ok(());
    }
    if !super::which("sddm-greeter-qt6") {
        return fail("Install the Qt 6 SDDM greeter first");
    }
    deploy(&source, Path::new("/"), select)
}

fn validate(source: &Path) -> Result<()> {
    for required in ["Main.qml", "metadata.desktop", "theme.conf"] {
        if !source.join(required).is_file() {
            return fail(format!("Missing SDDM theme file: {required}"));
        }
    }
    for file in walk(source)? {
        if !file.is_file() {
            return fail(format!("Invalid theme file: {}", file.display()));
        }
    }
    Ok(())
}

fn selected_config(original: &str) -> String {
    let mut result = String::new();
    let mut in_theme = false;
    let mut selected = false;
    for line in original.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_theme = trimmed == "[Theme]";
            result.push_str(line);
            result.push('\n');
            if in_theme && !selected {
                result.push_str(&format!("Current={THEME}\n"));
                selected = true;
            }
        } else if !(in_theme
            && line
                .split_once('=')
                .is_some_and(|(key, _)| key.trim() == "Current"))
        {
            result.push_str(line);
            result.push('\n');
        }
    }
    if !selected {
        result.push_str(&format!("\n[Theme]\nCurrent={THEME}\n"));
    }
    result
}

fn deploy(source: &Path, root: &Path, select: bool) -> Result<()> {
    validate(source)?;
    let themes = root.join("usr/share/sddm/themes");
    let dest = themes.join(THEME);
    check_parents(root, &dest)?;
    if fs::symlink_metadata(&dest).is_ok_and(|m| !m.is_dir() || m.file_type().is_symlink()) {
        return fail("Expected a regular SDDM theme directory");
    }
    let config = root.join("etc/sddm.conf");
    // Resolve an administrator's existing config symlink, as the old installer did.
    let config = if config.is_symlink() {
        config.canonicalize()?
    } else {
        config
    };
    check_parents(root, &config)?;
    let original = match fs::read_to_string(&config) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let rewritten = selected_config(original.as_deref().unwrap_or(""));
    let mut config_new = if select && original.as_deref() != Some(&rewritten) {
        fs::create_dir_all(config.parent().unwrap())?;
        let mut temp = tempfile::NamedTempFile::new_in(config.parent().unwrap())?;
        temp.write_all(rewritten.as_bytes())?;
        temp.as_file().set_permissions(
            fs::metadata(&config)
                .map(|m| m.permissions())
                .unwrap_or(fs::Permissions::from_mode(0o644)),
        )?;
        if original.is_some() {
            let backup = tempfile::Builder::new()
                .prefix("sddm.conf.eclipse-backup.")
                .tempfile_in(config.parent().unwrap())?;
            fs::copy(&config, backup.path())?;
            let (_, path) = backup.keep()?;
            println!("Saved SDDM configuration: {}", path.display());
        }
        Some(temp)
    } else {
        None
    };
    fs::create_dir_all(&themes)?;
    let staged = tempfile::Builder::new()
        .prefix(".eclipse-stage-")
        .tempdir_in(&themes)?;
    fs::set_permissions(staged.path(), fs::Permissions::from_mode(0o755))?;
    for file in walk(source)? {
        let output = staged.path().join(file.strip_prefix(source)?);
        fs::create_dir_all(output.parent().unwrap())?;
        for parent in output.parent().unwrap().ancestors() {
            fs::set_permissions(parent, fs::Permissions::from_mode(0o755))?;
            if parent == staged.path() {
                break;
            }
        }
        fs::copy(&file, &output)?; // Materialize shared wallpaper/icon symlinks.
        fs::set_permissions(&output, fs::Permissions::from_mode(0o644))?;
    }
    // Keep administrator overrides across theme updates.
    let user_config = dest.join("theme.conf.user");
    if user_config.is_file() && !staged.path().join("theme.conf.user").exists() {
        fs::copy(user_config, staged.path().join("theme.conf.user"))?;
        fs::set_permissions(
            staged.path().join("theme.conf.user"),
            fs::Permissions::from_mode(0o644),
        )?;
    }
    let backup = if dest.exists() {
        let slot = tempfile::Builder::new()
            .prefix(".eclipse-backup-")
            .tempdir_in(&themes)?;
        let path = slot.path().join(THEME);
        fs::rename(&dest, &path)?;
        let retained = slot.keep();
        println!("Saved previous theme: {}", retained.display());
        Some(path)
    } else {
        None
    };
    let result = (|| -> Result<()> {
        fs::rename(staged.path(), &dest)?;
        if let Some(temp) = config_new.take() {
            temp.persist(&config)?;
        }
        Ok(())
    })();
    if let Err(error) = result {
        if dest.exists() {
            fs::remove_dir_all(&dest)?;
        }
        if let Some(backup) = backup {
            fs::rename(backup, &dest)?;
        }
        return Err(error);
    }
    println!(
        "Installed {}{}",
        dest.display(),
        if select {
            "; selected for the next SDDM start"
        } else {
            ""
        }
    );
    Ok(())
}

pub(super) fn clean_backups(root: &Path, preview: bool) -> Result<()> {
    let mut dirs = Vec::new();
    let themes = root.join("usr/share/sddm/themes");
    if let Ok(entries) = fs::read_dir(&themes) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if name.starts_with(".eclipse-backup-")
                && fs::symlink_metadata(&path)
                    .is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
            {
                check_parents(root, &path)?;
                dirs.push(path);
            }
        }
    }
    let mut files = Vec::new();
    let etc = root.join("etc");
    if let Ok(entries) = fs::read_dir(&etc) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if name.starts_with("sddm.conf.eclipse-backup.")
                && fs::symlink_metadata(&path)
                    .is_ok_and(|m| m.is_file() && !m.file_type().is_symlink())
            {
                check_parents(root, &path)?;
                files.push(path);
            }
        }
    }
    dirs.sort();
    files.sort();
    if dirs.is_empty() && files.is_empty() {
        return Ok(());
    }
    if preview {
        for path in dirs.iter().chain(&files) {
            println!("Would remove {}", path.display());
        }
        return Ok(());
    }
    if root == Path::new("/") && !rustix::process::geteuid().is_root() {
        let status = Command::new("sudo")
            .arg(std::env::current_exe()?)
            .args(["clean-dev", "--sddm-backups"])
            .status()?;
        if !status.success() {
            return fail("SDDM backup cleanup failed");
        }
        return Ok(());
    }
    for dir in dirs {
        fs::remove_dir_all(&dir)?;
        println!("Deleted {}", dir.display());
    }
    for file in files {
        fs::remove_file(&file)?;
        println!("Deleted {}", file.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deployment_materializes_assets_backs_up_and_preserves_config() {
        let root = tempfile::tempdir().unwrap();
        let source = repo().join(".config/sddm/theme");
        fs::create_dir(root.path().join("etc")).unwrap();
        let original = "[General]\nNumlock=on\n[Theme]\nCurrent=old\nFont=Custom\n";
        fs::write(root.path().join("etc/sddm.conf"), original).unwrap();
        deploy(&source, root.path(), true).unwrap();
        let dest = root.path().join("usr/share/sddm/themes/eclipse-mountain");
        assert!(!dest.join("assets/background.png").is_symlink());
        assert_eq!(
            fs::read(dest.join("assets/background.png")).unwrap(),
            fs::read(repo().join("assets/hyprlock/eclipse-mountains.png")).unwrap()
        );
        let config = fs::read_to_string(root.path().join("etc/sddm.conf")).unwrap();
        assert!(config.contains("Current=eclipse-mountain"));
        assert!(config.contains("Font=Custom"));
        assert!(config.contains("Numlock=on"));
        assert_eq!(selected_config(&config), config);
        fs::write(dest.join("custom.txt"), "old theme data").unwrap();
        fs::write(dest.join("theme.conf.user"), "[General]\nFontFamily=Custom").unwrap();
        deploy(&source, root.path(), false).unwrap();
        assert_eq!(
            fs::read_to_string(dest.join("theme.conf.user")).unwrap(),
            "[General]\nFontFamily=Custom"
        );
        assert_eq!(
            fs::read_to_string(root.path().join("etc/sddm.conf")).unwrap(),
            config
        );
        let backups: Vec<_> = fs::read_dir(dest.parent().unwrap())
            .unwrap()
            .filter_map(|e| {
                let p = e.unwrap().path();
                p.file_name()?
                    .to_str()?
                    .starts_with(".eclipse-backup-")
                    .then_some(p)
            })
            .collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(
            fs::read_to_string(backups[0].join(THEME).join("custom.txt")).unwrap(),
            "old theme data"
        );
    }
    #[test]
    fn invalid_theme_does_not_change_system_files() {
        let root = tempfile::tempdir().unwrap();
        assert!(deploy(root.path(), root.path(), true).is_err());
        assert!(!root.path().join("usr").exists());
    }
}
