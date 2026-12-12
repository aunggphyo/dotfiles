use super::{Stats, storage};
use crate::common::{Result, fail, home};
use crate::workflows::runtime::{config, env_path};
use serde::Deserialize;
use std::{
    collections::HashSet,
    env, fs,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
};

const WARNING: &str = "Existing shells can write their in-memory history back. Clear it in those sessions or close them before cleanup.";

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Mode {
    Duplicates,
    #[default]
    All,
}

pub(super) fn history(shell: Option<&str>, mode: Mode, execute: bool) -> Result<Stats> {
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
    let scope = match mode {
        Mode::Duplicates => "Duplicate commands only. Keeps the newest copy.",
        Mode::All => "All saved commands.",
    };
    let note = format!("{name} on-disk history. {scope} {WARNING}");
    let Some(mut file) = storage::regular(&path, execute)? else {
        return Ok(Stats::empty(note));
    };
    if execute {
        file.lock()?;
    }
    let before = file.metadata()?;
    if execute {
        require_idle(name, &path, &before)?;
    }
    if mode == Mode::Duplicates {
        let content = storage::bytes(&mut file, 64 * 1024 * 1024)?;
        let records = history_records(name, &content)?;
        let mut seen = HashSet::new();
        let unique: Vec<_> = records
            .iter()
            .rev()
            .filter_map(|&(raw, command)| seen.insert(command).then_some(raw))
            .collect();
        let removed = records.len() - unique.len();
        let bytes = if removed == 0 {
            Some(0)
        } else if execute {
            let remaining: Vec<u8> = unique.into_iter().rev().flatten().copied().collect();
            let new_bytes = storage::replace_history(&path, &before, &remaining)?;
            Some(storage::allocated(&before).saturating_sub(new_bytes))
        } else {
            let remaining = unique.iter().map(|record| record.len() as u64).sum::<u64>();
            let block_size = before.blksize().max(512);
            let estimated = remaining.div_ceil(block_size).saturating_mul(block_size);
            Some(storage::allocated(&before).saturating_sub(estimated))
        };
        return Ok(Stats::new(Some(removed), bytes, note).at(path));
    }
    let count = storage::bytes(&mut file, 64 * 1024 * 1024)
        .ok()
        .and_then(|content| {
            history_records(name, &content)
                .ok()
                .map(|records| records.len())
        });
    let allocated = storage::allocated(&before);
    if execute && before.len() != 0 {
        let written = storage::replace_history(&path, &before, &[])?;
        return Ok(Stats::new(count, Some(allocated.saturating_sub(written)), note).at(path));
    }
    Ok(Stats::new(count, Some(allocated), note).at(path))
}

fn require_idle(name: &str, path: &Path, history: &fs::Metadata) -> Result<()> {
    let session_home = home()?;
    let own_pid = std::process::id().to_string();
    for process in fs::read_dir("/proc")?.flatten() {
        let dir = process.path();
        if process.file_name() == own_pid.as_str()
            || !process
                .file_name()
                .to_string_lossy()
                .bytes()
                .all(|byte| byte.is_ascii_digit())
            || !process.metadata().is_ok_and(|m| m.uid() == history.uid())
        {
            continue;
        }
        let comm = fs::read_to_string(dir.join("comm")).unwrap_or_default();
        let interactive = comm.trim() == name
            && fs::read_to_string(dir.join("stat"))
                .ok()
                .and_then(|stat| {
                    stat.rsplit_once(')').and_then(|(_, fields)| {
                        fields.split_whitespace().nth(4)?.parse::<i64>().ok()
                    })
                })
                .is_some_and(|tty| tty != 0);
        let same_home = fs::read(dir.join("environ"))
            .ok()
            .and_then(|env| {
                env.split(|&byte| byte == 0).find_map(|var| {
                    var.strip_prefix(b"HOME=")
                        .map(|value| PathBuf::from(std::ffi::OsStr::from_bytes(value)))
                })
            })
            .is_none_or(|home| home == session_home);
        let open = fs::read_dir(dir.join("fd"))
            .into_iter()
            .flatten()
            .flatten()
            .any(|fd| {
                fd.path()
                    .metadata()
                    .is_ok_and(|meta| meta.ino() == history.ino() && meta.dev() == history.dev())
            });
        if interactive && same_home || open {
            return fail(format!(
                "Another process may write {}. Close the active shell sessions and retry.",
                path.display()
            ));
        }
    }
    Ok(())
}

// Keep each record byte-for-byte, including Zsh's internal encoding,
// timestamps and Fish metadata.
fn history_records<'a>(shell: &str, data: &'a [u8]) -> Result<Vec<(&'a [u8], &'a [u8])>> {
    let lines = || data.split_inclusive(|&byte| byte == b'\n');
    let mut records = Vec::new();
    if data.contains(&0) {
        return fail("Shell history contains an unrecognized record");
    }
    match shell {
        "fish" => {
            for raw in history_blocks(data, |line| line.starts_with(b"- cmd: ")) {
                let mut lines = raw.split_inclusive(|&byte| byte == b'\n');
                let key = lines
                    .next()
                    .map(line_text)
                    .and_then(|line| line.strip_prefix(b"- cmd: "))
                    .filter(|command| !command.is_empty())
                    .ok_or("Unrecognized Fish history record")?;
                if lines.any(|line| !line.starts_with(b" ")) {
                    return fail("Unrecognized Fish history metadata");
                }
                records.push((raw, key));
            }
        }
        "zsh" => {
            let mut start = 0;
            let mut end = 0;
            for line in lines() {
                end += line.len();
                if line.ends_with(b"\\\n") {
                    continue;
                }
                let raw = &data[start..end];
                let mut command = line_text(raw);
                if let Some((prefix, text)) = command
                    .strip_prefix(b": ")
                    .and_then(|s| split_once(s, b';'))
                    && let Some((time, duration)) = split_once(prefix, b':')
                    && !time.is_empty()
                    && !duration.is_empty()
                    && time.iter().chain(duration).all(u8::is_ascii_digit)
                {
                    command = text;
                }
                records.push((raw, command));
                start = end;
            }
            if start != end {
                return fail("Zsh history ends in an unfinished continuation");
            }
        }
        "bash" => {
            let stamp = |line: &[u8]| {
                line.strip_prefix(b"#")
                    .is_some_and(|s| !s.is_empty() && s.iter().all(u8::is_ascii_digit))
            };
            if lines().any(|line| {
                let line = line_text(line);
                line.strip_prefix(b"#")
                    .and_then(|s| s.first())
                    .is_some_and(u8::is_ascii_digit)
                    && !stamp(line)
            }) {
                return fail(
                    "Ambiguous timestamp in Bash history. Only All is available for this file",
                );
            }
            if lines().any(|line| stamp(line_text(line))) {
                for raw in history_blocks(data, |line| stamp(line_text(line))) {
                    let (first, command) =
                        split_once(raw, b'\n').ok_or("Unfinished Bash history record")?;
                    if !stamp(first) || command.is_empty() {
                        return fail(
                            "Mixed or ambiguous Bash history. Only All is available for this file",
                        );
                    }
                    records.push((raw, line_text(command)));
                }
            } else if data.is_empty() {
                return Ok(records);
            } else {
                return fail(
                    "Bash history has no record boundaries for multiline commands. Only All is available for this file",
                );
            }
        }
        _ => unreachable!(),
    }
    if records.iter().any(|(_, command)| command.is_empty()) {
        return fail("Shell history contains an empty or unfinished record");
    }
    Ok(records)
}

fn split_once(data: &[u8], byte: u8) -> Option<(&[u8], &[u8])> {
    let split = data.iter().position(|b| *b == byte)?;
    Some((&data[..split], &data[split + 1..]))
}

fn line_text(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\n").unwrap_or(line)
}

fn history_blocks(data: &[u8], starts_record: impl Fn(&[u8]) -> bool) -> Vec<&[u8]> {
    let mut blocks = Vec::new();
    let mut start = 0;
    let mut end = 0;
    for line in data.split_inclusive(|&byte| byte == b'\n') {
        if end > start && starts_record(line) {
            blocks.push(&data[start..end]);
            start = end;
        }
        end += line.len();
    }
    if end > start {
        blocks.push(&data[start..end]);
    }
    blocks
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

#[cfg(test)]
mod tests {
    use super::history_records;

    #[test]
    fn bash_and_fish_keep_multiline_records_and_ignore_timestamps_for_matching() {
        let bash = "#11\nfirst\nsecond\n#12\nfirst\nsecond\n";
        let records = history_records("bash", bash.as_bytes()).unwrap();
        assert_eq!(
            records[0],
            (
                b"#11\nfirst\nsecond\n".as_slice(),
                b"first\nsecond".as_slice()
            )
        );
        assert_eq!(records[0].1, records[1].1);
        assert!(history_records("bash", b"old\n#11\nnew\n").is_err());
        assert!(history_records("bash", b"#11 extra\nnew\n").is_err());

        let fish = "- cmd: first\\nsecond\n  when: 11\n  paths:\n    - p\n- cmd: first\\nsecond\n  when: 12\n";
        let records = history_records("fish", fish.as_bytes()).unwrap();
        assert_eq!(
            records[0].0,
            b"- cmd: first\\nsecond\n  when: 11\n  paths:\n    - p\n"
        );
        assert_eq!(records[0].1, records[1].1);
        assert!(history_records("fish", b"- cmd: ok\nunknown").is_err());
    }
    #[test]
    fn zsh_matching_accepts_metafied_bytes_without_decoding_them() {
        let raw = b": 1:0;echo \x83\xA3\n: 2:0;echo \x83\xA3\n";
        let records = history_records("zsh", raw).unwrap();
        assert_eq!(records[0].1, records[1].1);
        assert_eq!(records[1].0, b": 2:0;echo \x83\xA3\n");
    }
}
