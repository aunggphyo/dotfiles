//! Native desktop workflows. Shell files and shell dispatch are not used.
mod capture;
pub(crate) use capture::screenshot_notification;
mod catalog;
mod compositor;
pub(crate) mod displays;
pub(crate) mod file_watch;
mod hardware;
pub(crate) mod night_light;
pub(crate) use hardware::{play_sound_file, sound_path};
mod menus;
pub(crate) use menus::emoji_catalog;
pub(crate) mod runtime;
pub(crate) use runtime::hypr;
mod services;
mod session;
mod spotlight;
pub(crate) use session::launch_update_terminal;
pub(crate) mod appearance;
pub(crate) mod ssh;
pub(crate) mod startup;
pub(crate) mod system;
mod wallpaper;

use crate::common::{Result, fail};
pub use catalog::COMMANDS;
use serde::Serialize;

#[derive(Serialize)]
pub struct Workflow {
    pub name: &'static str,
    pub former_path: &'static str,
    pub usage: &'static str,
    pub summary: &'static str,
    #[serde(skip)]
    pub handler: fn(&[String]) -> Result<()>,
}
pub fn lookup(name: &str) -> Option<&'static Workflow> {
    let name = name.replace('_', "-").replace(".bak", "-backup");
    let name = match name.as_str() {
        "updatemirrors" => "mirrors",
        other => other,
    };
    COMMANDS.iter().find(|entry| entry.name == name)
}
pub fn list(args: &[String]) -> Result<()> {
    match args {
        [] => {
            println!("Native desktop commands (use arch COMMAND --help):");
            for entry in COMMANDS {
                println!("  {:28} {}", entry.name, entry.summary)
            }
        }
        [flag] if flag == "--json" => println!("{}", serde_json::to_string_pretty(COMMANDS)?),
        [flag] if flag == "--help" || flag == "-h" => println!("Usage: arch commands [--json]"),
        _ => return fail("Usage: arch commands [--json]"),
    };
    Ok(())
}
pub fn execute(entry: &Workflow, args: &[String]) -> Result<()> {
    if args
        .iter()
        .take_while(|s| s.as_str() != "--")
        .any(|s| matches!(s.as_str(), "--help" | "-h"))
    {
        if matches!(entry.name, "audio" | "mirrors" | "rofi-ssh-menu" | "volume") {
            return (entry.handler)(&["--help".into()]);
        }
        if entry.name == "display" {
            println!(
                "Usage: arch display {}\n\narch display\n├── --get             Show focused monitor scale\n└── --scale FACTOR    Set and save focused monitor scale (1.2 = 120%)",
                entry.usage
            );
            return Ok(());
        }
        println!(
            "Usage: arch {} {}\n{}\nImplementation: Rust",
            entry.name, entry.usage, entry.summary
        );
        return Ok(());
    }
    (entry.handler)(args)
}

/// Import older active desktop configurations without reintroducing shell callers.
pub fn migrate_config(text: &str, lua: bool) -> String {
    let mut result = text.to_owned();
    for entry in COMMANDS {
        let relative = entry.former_path;
        if relative.is_empty() {
            continue;
        }
        for prefix in [
            "$HOME/.config/",
            "~/.config/",
            "${XDG_CONFIG_HOME:-$HOME/.config}/",
        ] {
            let old = format!("{prefix}{relative}");
            if !lua {
                for quote in ["\"", "'"] {
                    let quoted = format!("{quote}{old}{quote}");
                    let replacement = format!("{quote}$HOME/.local/bin/arch{quote} {}", entry.name);
                    result = result.replace(&format!("bash {quoted}"), &replacement);
                    result = result.replace(&quoted, &replacement);
                }
                result = result.replace(
                    &format!("\\\"{old}\\\""),
                    &format!("\\\"$HOME/.local/bin/arch\\\" {}", entry.name),
                );
            }
            result = result.replace(
                &format!("bash {old}"),
                &format!("$HOME/.local/bin/arch {}", entry.name),
            );
            result = result.replace(&old, &format!("$HOME/.local/bin/arch {}", entry.name));
        }
        if lua
            && let Some(name) = std::path::Path::new(relative)
                .file_name()
                .and_then(|s| s.to_str())
        {
            let variable = if relative.starts_with("hypr/user_scripts/") {
                "userScripts"
            } else {
                "scriptsDir"
            };
            result = result.replace(
                &format!("{variable} .. \"/{name}"),
                &format!("\"$HOME/.local/bin/arch {}", entry.name),
            );
        }
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unique_native_commands() {
        let mut names = std::collections::HashSet::new();
        for entry in COMMANDS {
            assert!(names.insert(entry.name));
            assert!(!entry.summary.is_empty());
        }
    }

    #[test]
    fn imports_legacy_callers_without_quoting_the_command_and_action_together() {
        assert_eq!(
            migrate_config(
                "bash \"$HOME/.config/hypr/scripts/touchpad.sh\" --toggle",
                false
            ),
            "\"$HOME/.local/bin/arch\" touchpad --toggle"
        );
        let json = r#"{"exec":"\"$HOME/.config/hypr/scripts/touchpad.sh\" --toggle"}"#;
        let migrated = migrate_config(json, false);
        let parsed: serde_json::Value = serde_json::from_str(&migrated).unwrap();
        assert_eq!(
            parsed["exec"],
            "\"$HOME/.local/bin/arch\" touchpad --toggle"
        );
        assert_eq!(
            migrate_config(r#"scriptsDir .. "/touchpad.sh --toggle""#, true),
            r#""$HOME/.local/bin/arch touchpad --toggle""#
        );
        assert_eq!(
            migrate_config("my unrelated command", false),
            "my unrelated command"
        );
    }

    #[test]
    fn configuration_tree_and_snapshot_have_no_shell_backends() {
        fn inspect(path: &std::path::Path) {
            for entry in std::fs::read_dir(path).unwrap() {
                let entry = entry.unwrap();
                let kind = entry.file_type().unwrap();
                if kind.is_dir() {
                    inspect(&entry.path());
                } else {
                    assert_ne!(
                        entry.path().extension().and_then(|s| s.to_str()),
                        Some("sh"),
                        "{}",
                        entry.path().display()
                    );
                }
            }
        }
        let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        inspect(&repo.join(".config"));
        for entry in crate::install::entries(repo).unwrap() {
            assert!(!entry.path.ends_with(".sh"), "{}", entry.path);
        }
    }
}
