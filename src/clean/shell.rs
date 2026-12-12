use super::{Stats, storage};
use crate::common::{Result, fail, home};
use crate::workflows::runtime::{config, env_path};
use std::{
    env,
    path::{Path, PathBuf},
};

const WARNING: &str = "Existing shells can write their in-memory history back. Clear it in those sessions or close them before cleanup.";

pub(super) fn history(shell: Option<&str>, execute: bool) -> Result<Stats> {
    let home = home()?;
    let login = env::var_os("SHELL").map(PathBuf::from);
    let parent = rustix::process::getppid().and_then(|pid| {
        std::fs::read_to_string(format!("/proc/{}/comm", pid.as_raw_nonzero())).ok()
    });
    let detected = parent
        .as_deref()
        .map(str::trim)
        .filter(|name| matches!(*name, "bash" | "zsh" | "fish"))
        .or_else(|| {
            login
                .as_deref()
                .and_then(Path::file_name)
                .and_then(|n| n.to_str())
        });
    let name = shell
        .or(detected)
        .ok_or("Shell unknown. Choose --shell-type zsh, bash, or fish")?;
    let path = locate(&home, name, detected == Some(name))?;
    let note = format!("{name} on-disk history. {WARNING}");
    let Some(file) = storage::regular(&path, execute)? else {
        return Ok(Stats::empty(note));
    };
    let before = file.metadata()?;
    if execute {
        file.lock()?;
        let before = file.metadata()?;
        storage::verify(&before)?;
        file.set_len(0)?;
        // Bytes assigned to the on-disk file, including any entries whose
        // multiline command format makes counting ambiguous.
        return Ok(Stats::new(
            None,
            Some(storage::allocated(&before).saturating_sub(storage::allocated(&file.metadata()?))),
            note,
        ));
    }
    Ok(Stats::new(None, Some(storage::allocated(&before)), note))
}

fn locate(home: &Path, name: &str, use_environment: bool) -> Result<PathBuf> {
    let (path, data) = match name {
        "zsh" | "bash" => {
            let default = home.join(if name == "zsh" {
                ".zsh_history"
            } else {
                ".bash_history"
            });
            let exported = use_environment.then(|| env::var_os("HISTFILE")).flatten();
            let path = match exported {
                Some(value) if value.is_empty() => {
                    return fail("The selected shell has disabled its history file");
                }
                Some(value) => PathBuf::from(value),
                None => {
                    let startup = if name == "zsh" {
                        let zdot = env_path("ZDOTDIR").unwrap_or_else(|| home.to_owned());
                        vec![
                            zdot.join(".zshenv"),
                            zdot.join(".zprofile"),
                            zdot.join(".zshrc"),
                            zdot.join(".zlogin"),
                        ]
                    } else {
                        vec![
                            home.join(".profile"),
                            home.join(".bash_profile"),
                            home.join(".bash_login"),
                            home.join(".bashrc"),
                        ]
                    };
                    configured_path(home, &startup)?.unwrap_or(default)
                }
            };
            (path, None)
        }
        "fish" => {
            let conf = config()?.join("fish");
            let exported = use_environment
                .then(|| env::var("fish_history").ok())
                .flatten();
            let name = match exported {
                Some(value) => value,
                None => fish_name(&conf)?.unwrap_or_else(|| "fish".into()),
            };
            if name.is_empty() {
                return fail("Fish history is disabled for this session");
            }
            if !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
            {
                return fail("Fish history session name cannot be verified");
            }
            let data = env_path("XDG_DATA_HOME")
                .unwrap_or_else(|| home.join(".local/share"))
                .join("fish");
            (data.join(format!("{name}_history")), Some(data))
        }
        _ => return fail("Shell cleanup supports Zsh, Bash, and Fish"),
    };
    if !path.is_absolute() {
        return fail(
            "Shell history uses a relative path. Export the absolute HISTFILE from that shell",
        );
    }
    if let Some(data) = data {
        if path.parent() == Some(data.as_path()) && !data.starts_with(home.join(".ssh")) {
            return Ok(path);
        }
    } else {
        let state = env_path("XDG_STATE_HOME").unwrap_or_else(|| home.join(".local/state"));
        let in_state = path.starts_with(&state) && !path.starts_with(state.join("arch"));
        let in_home_history =
            path.parent() == Some(home) || path.starts_with(home.join(".history"));
        let history_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.to_ascii_lowercase().contains("hist"));
        let protected_format = path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
            matches!(
                s.to_ascii_lowercase().as_str(),
                "toml"
                    | "json"
                    | "ini"
                    | "conf"
                    | "cfg"
                    | "yaml"
                    | "yml"
                    | "xml"
                    | "db"
                    | "sqlite"
                    | "pem"
                    | "pub"
                    | "key"
                    | "zsh"
                    | "sh"
                    | "fish"
            )
        });
        if history_name
            && !protected_format
            && (in_home_history || in_state)
            && !path.starts_with(home.join(".ssh"))
            && !path.starts_with(home.join(".config"))
            && !path.starts_with(home.join("Documents"))
            && !path.starts_with(home.join("Pictures"))
        {
            return Ok(path);
        }
    }
    fail("Configured shell history is outside the approved history paths")
}

fn configured_path(home: &Path, paths: &[PathBuf]) -> Result<Option<PathBuf>> {
    let mut selected = None;
    let state = env_path("XDG_STATE_HOME");
    for path in paths {
        let content = storage::read_text(path, 512 * 1024)?.unwrap_or_default();
        for line in content.lines().map(str::trim) {
            let line = line.strip_prefix("export ").unwrap_or(line);
            if line.starts_with('#') {
                continue;
            }
            if line == "unset HISTFILE" {
                return fail("The shell configuration disables HISTFILE");
            }
            let Some(value) = line.strip_prefix("HISTFILE=") else {
                if line.contains("HISTFILE=") {
                    return fail(
                        "Dynamic HISTFILE configuration. Export the actual HISTFILE when running cleanup",
                    );
                }
                continue;
            };
            let token = value.split(" #").next().unwrap_or_default().trim();
            let (token, expand) =
                if let Some(inner) = token.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
                    (inner, false)
                } else {
                    (
                        token
                            .strip_prefix('"')
                            .and_then(|s| s.strip_suffix('"'))
                            .unwrap_or(token),
                        true,
                    )
                };
            selected = [
                ("~/", (expand && !value.starts_with('"')).then_some(home)),
                ("$HOME/", expand.then_some(home)),
                ("${HOME}/", expand.then_some(home)),
                ("$XDG_STATE_HOME/", state.as_deref().filter(|_| expand)),
                ("${XDG_STATE_HOME}/", state.as_deref().filter(|_| expand)),
            ]
            .iter()
            .find_map(|(prefix, root)| {
                root.and_then(|root| token.strip_prefix(prefix).map(|tail| root.join(tail)))
            })
            .or_else(|| token.starts_with('/').then(|| PathBuf::from(token)));
            if selected.is_none()
                || token.contains(['`', '\\', ';'])
                || token.matches('$').count() > usize::from(token.starts_with('$'))
            {
                return fail(
                    "Custom HISTFILE cannot be verified. Export its absolute path when running cleanup",
                );
            }
            if token.contains(' ') && !value.starts_with(['\'', '"']) {
                return fail(
                    "Dynamic HISTFILE configuration. Export the actual HISTFILE when running cleanup",
                );
            }
        }
    }
    Ok(selected)
}

fn fish_name(config: &Path) -> Result<Option<String>> {
    let vars = storage::read_text(&config.join("fish_variables"), 512 * 1024)?.unwrap_or_default();
    let mut name = vars
        .lines()
        .filter_map(|line| line.strip_prefix("SETUVAR "))
        .filter_map(|line| {
            line.split_whitespace()
                .last()?
                .strip_prefix("fish_history:")
        })
        .last()
        .map(str::to_owned);
    let startup = storage::read_text(&config.join("config.fish"), 512 * 1024)?.unwrap_or_default();
    for line in startup
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("set ") && l.split_whitespace().any(|w| w == "fish_history"))
    {
        let mut words = line.split_whitespace().skip_while(|w| *w != "fish_history");
        words.next();
        let value = words
            .next()
            .ok_or("Fish history configuration requires an exported fish_history value")?;
        name = Some(value.trim_matches(['\'', '"']).to_owned());
    }
    Ok(name)
}
