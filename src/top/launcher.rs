//! Generate an XDG desktop entry with the installed executable's absolute
//! path. Desktop sessions often lack ~/.local/bin on their PATH.
use crate::common::{Result, fail};
use std::{os::unix::fs::PermissionsExt, path::Path};

pub const PATH: &str = ".local/share/applications/io.github.arch.SystemMonitor.desktop";

pub fn contents(home: &Path) -> Result<String> {
    let executable = home.join(crate::desktop::INSTALL_PATH);
    let executable = executable
        .to_str()
        .ok_or("Non-UTF8 monitor executable path")?;
    if executable.contains(['\r', '\n']) {
        return fail("Invalid monitor executable path");
    }
    // Exec has an extra layer of quoting on top of desktop-entry value
    // escaping. Percent signs are field-code escapes even inside quotes.
    let mut quoted = String::new();
    for ch in executable.chars() {
        match ch {
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '`' | '$' => {
                quoted.push_str(r"\\");
                quoted.push(ch);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(ch),
        }
    }
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName=Arch System Monitor\nComment=View system resources and manage applications\nIcon=utilities-system-monitor\nExec=\"{quoted}\" top --launch\nTerminal=false\nCategories=System;Monitor;\nKeywords=top;cpu;memory;processes;\n"
    ))
}

pub fn install(home: &Path) -> Result<()> {
    let path = home.join(PATH);
    crate::common::check_parents(home, &path)?;
    crate::common::write_atomic(&path, contents(home)?.as_bytes())?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644))?;
    Ok(())
}
