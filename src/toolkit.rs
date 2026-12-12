//! Local installation, diagnostics and compatibility names for native workflows.
use crate::common::*;
use std::{env, fs};

pub fn install_binary(args: &[String]) -> Result<()> {
    let apply = match args {
        [] => false,
        [flag] if flag == "--apply" => true,
        [flag] if flag == "--help" || flag == "-h" => {
            println!(
                "Usage: arch install --binary [--apply]\nPreview by default; atomically replaces ~/.local/bin/arch and backs up an existing file."
            );
            return Ok(());
        }
        _ => return fail("Usage: arch install --binary [--apply]"),
    };
    let home = home()?;
    let dest = home.join(crate::desktop::INSTALL_PATH);
    check_parents(&home, &dest)?;
    let launcher = home.join(crate::top::launcher::PATH);
    let cleanup = home.join(crate::top::launcher::CLEANUP_PATH);
    for path in [&launcher, &cleanup] {
        check_parents(&home, path)?;
        if path.is_dir() && !is_link(path) {
            return fail("Arch launcher destination is a directory");
        }
    }
    if dest.is_dir() && !is_link(&dest) {
        return fail("Binary destination is a directory");
    }
    if !apply {
        println!(
            "Would install {} -> {}",
            env::current_exe()?.display(),
            dest.display()
        );
        println!(
            "Would install embedded Waybar module -> {}",
            home.join(crate::waybar::tooltips::INSTALL_PATH).display()
        );
        println!(
            "Would install system monitor launcher -> {}",
            launcher.display()
        );
        println!(
            "Would install Cleanup Manager launcher -> {}",
            cleanup.display()
        );
        return Ok(());
    }
    let mut staged = tempfile::NamedTempFile::new_in({
        mkdir(dest.parent().unwrap())?;
        dest.parent().unwrap()
    })?;
    copy(&env::current_exe()?, staged.path())?;
    if exists(&dest) {
        let backup = home.join(".local/state/arch/backups");
        check_parents(&home, &backup.join(".probe"))?;
        mkdir(&backup)?;
        let saved = tempfile::Builder::new()
            .prefix("binary-")
            .tempdir_in(backup)?
            .keep();
        if is_link(&dest) {
            std::os::unix::fs::symlink(fs::read_link(&dest)?, saved.join("arch"))?;
        } else {
            copy(&dest, &saved.join("arch"))?;
        }
        println!("Previous binary: {}", saved.join("arch").display());
    }
    use std::io::Write;
    staged.flush()?;
    staged.as_file().sync_all()?;
    staged.persist(&dest)?;
    crate::waybar::tooltips::install()?;
    crate::top::launcher::install(&home)?;
    crate::top::launcher::install_cleanup(&home)?;
    println!("Installed {}", dest.display());
    Ok(())
}

pub fn doctor() -> Result<()> {
    println!(
        "Arch {}\nRepository: {}",
        env!("CARGO_PKG_VERSION"),
        repo().display()
    );
    let mut missing = Vec::new();
    for (tool, purpose) in [
        ("hyprctl", "Hyprland session"),
        ("waybar", "panel"),
        ("quickshell", "launcher, search, overview and calendar"),
        ("rofi", "menus"),
        ("pamixer", "volume"),
        ("pactl", "audio device selection and change events"),
        ("fcitx5", "configured input languages"),
        ("systemctl", "desktop user services"),
        ("notify-send", "notifications"),
        ("cava", "audio visualization"),
        ("curl", "weather requests"),
        ("luac", "Lua validation"),
        ("zsh", "shell configuration validation"),
    ] {
        let found = crate::install::which(tool);
        println!(
            "{} {tool}: {purpose}",
            if found { "OK     " } else { "MISSING" }
        );
        if !found {
            missing.push(tool);
        }
    }
    println!(
        "Hyprland session: {}",
        if env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|s| !s.is_empty()) {
            "active"
        } else {
            "not detected"
        }
    );
    crate::install::entries(&repo())?;
    if missing.is_empty() {
        Ok(())
    } else {
        fail(format!("Missing dependencies: {}", missing.join(", ")))
    }
}

// Compatibility spelling for native commands only.
pub fn workflow(args: &[String]) -> Result<()> {
    let Some(name) = args
        .first()
        .filter(|s| !matches!(s.as_str(), "--help" | "-h"))
    else {
        return crate::workflows::list(&[]);
    };
    let entry = crate::workflows::lookup(name)
        .ok_or_else(|| format!("Unknown native command: {name}; use arch commands"))?;
    crate::workflows::execute(entry, &args[1..])
}
