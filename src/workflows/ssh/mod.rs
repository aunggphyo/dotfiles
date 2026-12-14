//! The SSH manager, combining `~/.ssh/config` discovery with an encrypted local overlay.
pub(crate) mod connection;
mod gui;
mod identities;
pub(crate) mod ui;
mod vault;
use super::runtime::*;
use crate::common::{Result, fail, home};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, BufRead, IsTerminal, Read, Write},
    path::{Path, PathBuf},
};
use vault::{Index, Sealed, Secret, Session, Store};
use zeroize::Zeroizing;

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Auth {
    #[default]
    Key,
    Password,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Host {
    // Keep matching the original Host block for ProxyJump, IdentityFile, etc.
    alias: String,
    hostname: String,
    user: String,
    port: Option<u16>,
    auth: Auth,
    credential: Option<Sealed>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    identity_file: String,
}
impl Host {
    fn aad(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&(
            "arch ssh host v1",
            &self.alias,
            &self.hostname,
            &self.user,
            self.port,
            self.auth,
        ))?)
    }
}

#[derive(Default)]
struct ConfigWatch {
    import_invalid: Option<usize>,
    files: BTreeSet<PathBuf>,
    directories: BTreeSet<PathBuf>,
}

fn configured(
    path: &Path,
    home: &Path,
    hosts: &mut BTreeMap<String, Host>,
    current: &mut Vec<String>,
    stack: &mut Vec<PathBuf>,
    watch: &mut ConfigWatch,
) {
    watch.files.insert(path.to_owned());
    let Ok(real) = path.canonicalize() else {
        return;
    };
    if !real.is_file() || stack.contains(&real) || stack.len() >= 16 {
        return;
    }
    stack.push(real);
    configured_text(&text(path), home, hosts, current, stack, watch);
    stack.pop();
}

fn configured_text(
    contents: &str,
    home: &Path,
    hosts: &mut BTreeMap<String, Host>,
    current: &mut Vec<String>,
    stack: &mut Vec<PathBuf>,
    watch: &mut ConfigWatch,
) {
    for line in contents.lines() {
        let line = line.trim();
        let Some((k, rest)) = line.split_once(|c: char| c == '=' || c.is_whitespace()) else {
            continue;
        };
        if ![
            "host",
            "match",
            "include",
            "hostname",
            "user",
            "port",
            "identityfile",
        ]
        .iter()
        .any(|word| k.eq_ignore_ascii_case(word))
        {
            continue;
        }
        let Ok(words) = gio::glib::shell_parse_argv(rest.trim_start_matches([' ', '\t', '=']))
        else {
            continue;
        };
        if watch.import_invalid.is_some()
            && words.len() != 1
            && ["hostname", "port", "user", "identityfile"]
                .iter()
                .any(|v| k.eq_ignore_ascii_case(v))
        {
            for name in current.iter() {
                hosts.get_mut(name).unwrap().port = Some(0);
            }
            continue;
        }
        let mut values = words.iter().filter_map(|v| v.to_str());
        if k.eq_ignore_ascii_case("Include") {
            for pattern in values {
                let pattern = if let Some(relative) = pattern.strip_prefix("~/") {
                    home.join(relative)
                } else {
                    home.join(".ssh").join(pattern)
                };
                let mut directory = PathBuf::new();
                for component in pattern.parent().into_iter().flat_map(Path::components) {
                    if component
                        .as_os_str()
                        .to_string_lossy()
                        .contains(['*', '?', '['])
                    {
                        break;
                    }
                    directory.push(component);
                }
                if let Some(existing) = directory.ancestors().find(|path| path.is_dir()) {
                    watch.directories.insert(existing.to_owned());
                }
                if let Some(pattern) = pattern.to_str()
                    && let Ok(paths) = glob::glob(pattern)
                {
                    for child in paths.flatten() {
                        configured(&child, home, hosts, &mut current.clone(), stack, watch);
                    }
                }
            }
            continue;
        }
        if k.eq_ignore_ascii_case("Host") {
            *current = values
                .filter(|s| {
                    let literal = !s.contains(['*', '?', '!']);
                    if !literal && let Some(n) = watch.import_invalid.as_mut() {
                        *n += 1;
                    }
                    literal
                })
                .map(str::to_owned)
                .collect();
            for alias in current.iter() {
                hosts.entry(alias.clone()).or_insert_with(|| Host {
                    alias: alias.clone(),
                    ..Host::default()
                });
            }
        } else if k.eq_ignore_ascii_case("Match") {
            current.clear();
        } else if let Some(v) = values.next() {
            for alias in current.iter() {
                let host = hosts.get_mut(alias).unwrap();
                if k.eq_ignore_ascii_case("HostName") && host.hostname.is_empty() {
                    host.hostname = v.into()
                }
                if k.eq_ignore_ascii_case("User") && host.user.is_empty() {
                    host.user = v.into()
                }
                if k.eq_ignore_ascii_case("IdentityFile") && host.identity_file.is_empty() {
                    host.identity_file = v.into();
                }
                if k.eq_ignore_ascii_case("Port") && host.port.is_none() {
                    host.port = v.parse().ok().or(watch.import_invalid.map(|_| 0))
                }
            }
        }
    }
}

fn visible(index: &Index) -> Result<BTreeMap<String, Host>> {
    visible_with_watch(index).map(|(hosts, _)| hosts)
}

fn visible_with_watch(index: &Index) -> Result<(BTreeMap<String, Host>, ConfigWatch)> {
    let home = home()?;
    let mut hosts = BTreeMap::new();
    let mut watch = ConfigWatch::default();
    configured(
        &home.join(".ssh/config"),
        &home,
        &mut hosts,
        &mut vec![],
        &mut vec![],
        &mut watch,
    );
    hosts.retain(|name, _| !index.hidden.contains(name));
    hosts.extend(index.hosts.clone());
    watch.directories.insert(home.join(".ssh"));
    Ok((hosts, watch))
}
fn valid_destination(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".:_-%".contains(&b))
}
fn valid_hostname(value: &str) -> bool {
    if value.contains(':') {
        let (address, scope) = value.split_once('%').unwrap_or((value, ""));
        return address.parse::<std::net::Ipv6Addr>().is_ok()
            && (!value.contains('%') || valid_username(scope));
    }
    let name = value.strip_suffix('.').unwrap_or(value);
    !name.is_empty()
        && name.len() <= 253
        && name.split('.').all(|part| {
            !part.is_empty()
                && part.len() <= 63
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        })
}

fn valid_username(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn discover_key_files() -> Result<Vec<String>> {
    let ssh = home()?.join(".ssh");
    let mut files = fs::read_dir(&ssh)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("id_") && !n.ends_with(".pub"))
        })
        .filter_map(|p| p.to_str().map(str::to_owned))
        .collect::<Vec<_>>();
    files.sort();
    Ok(files)
}

fn read_private_key(path: &str, pass: Secret) -> Result<Secret> {
    if path.is_empty() {
        return fail("Select or enter a private key path");
    }
    use std::os::unix::fs::OpenOptionsExt;
    let file = fs::File::options()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32)
        .open(crate::common::absolute(path)?)?;
    let meta = file.metadata()?;
    let len = meta.len();
    if !meta.is_file() || len > 1024 * 1024 {
        return fail("Select a private key file under 1 MiB");
    }
    let mut key = Secret::new(Vec::with_capacity(len as usize + 1));
    file.take(len + 1).read_to_end(&mut key)?;
    if key.len() != len as usize
        || !key.starts_with(b"-----BEGIN ")
        || !key.windows(12).any(|v| v == b"PRIVATE KEY-")
    {
        return fail("Invalid private key file");
    }
    let mut bytes = Secret::new(Vec::with_capacity(pass.len() + 1 + key.len()));
    bytes.extend_from_slice(&pass);
    bytes.push(0);
    bytes.extend_from_slice(&key);
    Ok(bytes)
}

pub(crate) fn harden() -> Result<()> {
    rustix::process::setrlimit(
        rustix::process::Resource::Core,
        rustix::process::Rlimit {
            current: Some(0),
            maximum: Some(0),
        },
    )?;
    Ok(())
}

const KEYHINTS_TREE: &str = "ssh
├── --keys\tShow SSH manager keyboard shortcuts
└── shortcuts
    ├── Enter\tActivate focused action or unlock vault
    ├── Up / Down\tNavigate host list
    ├── Shift+F10 / Menu\tOpen host actions (or right-click)
    ├── F3 / Ctrl+N\tAdd host
    ├── F2\tEdit selected host
    ├── F5 / Ctrl+D\tDuplicate selected host
    ├── F8 / Ctrl+Delete\tDelete selected host
    ├── F4 / Ctrl+L\tOpen vault settings
    ├── F9 / Ctrl+,\tOpen SSH settings
    ├── Ctrl+Enter\tSave host form
    ├── Ctrl+Shift+T\tNew session
    ├── Ctrl+Shift+W\tClose session tab
    └── Esc\tDismiss menu or terminal search";

pub fn command(args: &[String]) -> Result<()> {
    match args {
        [] => gui::run(gui::Route::Hosts),
        [flag] if matches!(flag.as_str(), "--help" | "-h") => {
            println!(
                "Usage: arch rofi-ssh-menu [--keys]\nOpen SSH Manager (Super+C).\n\n{}",
                crate::common::align_help(KEYHINTS_TREE)
            );
            Ok(())
        }
        [flag] if matches!(flag.as_str(), "--keys" | "--keyhints") => {
            println!("{}", crate::common::align_help(KEYHINTS_TREE));
            Ok(())
        }
        _ => fail("Usage: arch rofi-ssh-menu [--keys]"),
    }
}

pub(super) fn ssh_command(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return gui::run(gui::Route::Hosts);
    }
    if matches!(args, [flag] if matches!(flag.as_str(), "--keys" | "--keyhints")) {
        return command(args);
    }
    if matches!(args, [flag] if matches!(flag.as_str(), "--help" | "-h")) {
        println!(
            "Usage: arch ssh [manager [--add | --edit <host> | --sessions | --keys | --settings]]"
        );
        return Ok(());
    }
    let Some(("manager", flags)) = args
        .split_first()
        .map(|(name, flags)| (name.as_str(), flags))
    else {
        return fail(
            "Usage: arch ssh [manager [--add | --edit <host> | --sessions | --keys | --settings]]",
        );
    };
    let route = gui::Route::parse(flags)?;
    gui::run(route)
}

struct EchoGuard<'a> {
    fd: io::StdinLock<'a>,
    saved: Option<rustix::termios::Termios>,
}

impl Drop for EchoGuard<'_> {
    fn drop(&mut self) {
        if let Some(saved) = &self.saved {
            let _ =
                rustix::termios::tcsetattr(&self.fd, rustix::termios::OptionalActions::Now, saved);
        }
    }
}

fn read_terminal_secret(prompt: &str) -> Result<Secret> {
    let stdin = io::stdin();
    let is_tty = stdin.is_terminal();
    let lock = stdin.lock();
    let saved = if is_tty {
        let mut termios = rustix::termios::tcgetattr(&lock)?;
        let original = termios.clone();
        termios
            .local_modes
            .remove(rustix::termios::LocalModes::ECHO);
        rustix::termios::tcsetattr(&lock, rustix::termios::OptionalActions::Now, &termios)?;
        Some(original)
    } else {
        None
    };
    let mut guard = EchoGuard { fd: lock, saved };
    if is_tty {
        print!("{prompt}");
        io::stdout().flush()?;
    }
    let mut line = Zeroizing::new(String::new());
    let bytes = guard.fd.read_line(&mut line)?;
    if is_tty {
        println!();
    }
    if bytes == 0 && line.is_empty() {
        return Ok(Zeroizing::new(Vec::new()));
    }
    while line.ends_with('\n') || line.ends_with('\r') {
        line.pop();
    }
    Ok(Zeroizing::new(line.as_bytes().to_vec()))
}

pub(crate) fn init_vault() -> Result<()> {
    harden()?;
    let (mut store, mut index) = Store::load()?;
    if index.has_vault() {
        println!("SSH vault already initialized.");
        return Ok(());
    }
    println!("Set a master password for the SSH vault (press Enter to skip):");
    for attempt in 0..3 {
        let pass = read_terminal_secret("Master password: ")?;
        if pass.is_empty() {
            println!(
                "Skipped SSH vault setup. You can set a master password later in the SSH manager."
            );
            return Ok(());
        }
        let confirm = read_terminal_secret("Confirm master password: ")?;
        let mut session = Session::default();
        match session.unlock_with_password(&mut index, pass, Some(confirm), None, None) {
            Ok(()) => {
                store.save(&index)?;
                session.lock();
                println!("Initialized SSH vault at {}", store.file_path().display());
                return Ok(());
            }
            Err(err) if attempt < 2 => {
                eprintln!("{err}. Try again.");
            }
            Err(_) => {
                eprintln!("Skipped SSH vault setup after repeated mismatches.");
                return Ok(());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_preserves_aliases_and_reads_includes_without_following_cycles() {
        let home = tempfile::tempdir().unwrap();
        let ssh = home.path().join(".ssh");
        fs::create_dir_all(ssh.join("hosts")).unwrap();
        let config = ssh.join("config");
        fs::write(&config, "Include hosts/*\nHost main alias\n HostName example.org\n Port 2222\nMatch all\n User elsewhere\n").unwrap();
        fs::write(
            ssh.join("hosts/one"),
            "Include config\nHost staging # named alias\n User deploy\nHost *.internal !excluded\n",
        )
        .unwrap();
        let mut hosts = BTreeMap::new();
        configured(
            &config,
            home.path(),
            &mut hosts,
            &mut vec![],
            &mut vec![],
            &mut ConfigWatch::default(),
        );
        assert_eq!(
            hosts.keys().map(String::as_str).collect::<Vec<_>>(),
            ["alias", "main", "staging"]
        );
        assert_eq!(hosts["main"].hostname, "example.org");
        assert_eq!(hosts["alias"].port, Some(2222));
        assert!(hosts["main"].user.is_empty());
        assert_eq!(hosts["staging"].user, "deploy");
    }

    #[test]
    fn destination_validation_rejects_flags_and_whitespace() {
        assert!(valid_destination("prod.example.org"));
        assert!(valid_destination("2001:db8::1"));
        assert!(valid_destination("fe80::1%eth0"));
        assert!(!valid_destination(""));
        assert!(!valid_destination("-oProxyCommand=id"));
        assert!(!valid_destination("host name"));
    }
}
