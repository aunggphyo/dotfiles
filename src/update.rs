use crate::common::{Result, check_parents, fail, home};
use std::fs;

const USAGE: &str = "Usage: arch update [--skip-mirrors | --refresh-mirrors]
Mirror refresh is skipped by default. Use --refresh-mirrors to run Reflector.
Apply the current checkout with backups, preserving local edits on conflicts.
Use install.sh --update to pull main, rebuild the CLI and apply the desktop.
Rerun the same command after a failure to resume with the saved merge base.";

pub fn run(args: &[String]) -> Result<()> {
    let refresh_mirrors = match args {
        [] => false,
        [flag] if flag == "--skip-mirrors" => false,
        [flag] if flag == "--refresh-mirrors" => true,
        [flag] if matches!(flag.as_str(), "-h" | "--help") => {
            println!("{USAGE}");
            return Ok(());
        }
        _ => return fail(USAGE),
    };
    let home = home()?.canonicalize()?;
    let pending = home.join(".local/state/arch/update-base");
    check_parents(&home, &pending)?;
    let saved = match fs::read_to_string(&pending) {
        Ok(value) => {
            if !matches!(value.len(), 40 | 64) || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
                return fail("Invalid saved update revision");
            }
            Some(value)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    // A standalone apply has no pre-pull revision. Preserve differences from HEAD.
    let base = saved.as_deref().unwrap_or("HEAD");
    crate::install::apply_update(base, refresh_mirrors)?;
    if saved.is_some() {
        fs::remove_file(pending)?;
    }
    Ok(())
}

/// Run in a terminal so the installer can prompt for package privileges.
pub(crate) fn launch() -> Result<()> {
    let start = || -> Result<()> {
        let script = home()?.join("dotfiles/install.sh");
        if !script.is_file() {
            return fail("Missing ~/dotfiles/install.sh. Run the curl installer first.");
        }
        crate::workflows::launch_update_terminal(&script)
    };
    let result = start();
    if let Err(error) = &result {
        crate::workflows::runtime::notify("Dotfiles update failed", &error.to_string());
    }
    result
}
