use crate::{
    common::{Result, fail},
    install::entries,
    snapshot,
};
use std::{fs, path::Path, process::Command};

fn tool(name: &str, path: &Path, args: &[&str]) -> Result<()> {
    let status = Command::new(name)
        .args(args)
        .arg(path)
        .status()
        .map_err(|error| format!("Cannot validate {} with {name}: {error}", path.display()))?;
    if status.success() {
        Ok(())
    } else {
        fail(format!("Validation failed for {} ({name})", path.display()))
    }
}

pub fn check(repo: &Path) -> Result<()> {
    let files = entries(repo)?;
    crate::install::zen::validate(repo)?;
    let mut checked = 0usize;
    for entry in files {
        if entry.link.is_some() {
            continue;
        }
        let path = repo.join(&entry.path);
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("");
        match extension {
            "sh" => {
                tool("bash", &path, &["-n"])?;
                checked += 1;
            }
            "lua" => {
                tool("luac", &path, &["-p"])?;
                checked += 1;
            }
            "json" => {
                let data = fs::read(&path)?;
                if let Err(json_error) = serde_json::from_slice::<serde_json::Value>(&data) {
                    let text = String::from_utf8(data)
                        .map_err(|error| format!("Invalid JSON in {}: {error}", path.display()))?;
                    snapshot::jsonc(&text).map_err(|error| {
                        format!(
                            "Invalid JSON/JSONC in {}: {json_error}; {error}",
                            path.display()
                        )
                    })?;
                }
                checked += 1;
            }
            "jsonc" => {
                snapshot::jsonc(&fs::read_to_string(&path)?)
                    .map_err(|error| format!("Invalid JSONC in {}: {error}", path.display()))?;
                checked += 1;
            }
            "toml" => {
                toml::from_str::<toml::Value>(&fs::read_to_string(&path)?)
                    .map_err(|error| format!("Invalid TOML in {}: {error}", path.display()))?;
                checked += 1;
            }
            "zshrc" | "zsh" => {
                tool("zsh", &path, &["-n"])?;
                checked += 1;
            }
            _ => {}
        }
    }
    println!("Validated {checked} config and script files.");
    Ok(())
}
