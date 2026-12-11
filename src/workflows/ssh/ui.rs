//! Stdin/stdout JSON-line backend for the QuickShell SSH Manager popup.
use super::{
    Auth, Index, Result, Secret, Session, Store, connection, discover_key_files, harden,
    read_private_key, valid_destination, visible,
};
use crate::common::fail;
use serde::{Deserialize, Serialize};
use std::{
    env,
    io::{self, BufRead, BufWriter, Stdout, Write},
    sync::{Arc, Mutex},
    time::Duration,
};
use zeroize::{Zeroize, Zeroizing};

#[derive(Default)]
struct SecretText(Zeroizing<String>);

impl<'de> Deserialize<'de> for SecretText {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        String::deserialize(deserializer).map(|s| Self(Zeroizing::new(s)))
    }
}

impl SecretText {
    fn into_secret(self) -> Secret {
        Zeroizing::new(self.0.as_bytes().to_vec())
    }
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    Refresh,
    TerminalOptions,
    Unlock {
        master: SecretText,
        #[serde(default)]
        confirm: Option<SecretText>,
    },
    Lock,
    SaveHost {
        #[serde(default)]
        source: Option<String>,
        #[serde(default)]
        duplicate: bool,
        name: String,
        hostname: String,
        #[serde(default)]
        port: String,
        #[serde(default)]
        user: String,
        auth: Auth,
        #[serde(default = "default_key_mode", rename = "keyMode")]
        key_mode: String,
        #[serde(default, rename = "keyPath")]
        key_path: String,
        #[serde(default)]
        passphrase: SecretText,
        #[serde(default)]
        password: SecretText,
        #[serde(default, rename = "replaceCredential")]
        replace_credential: bool,
        #[serde(default)]
        master: Option<SecretText>,
        #[serde(default)]
        confirm: Option<SecretText>,
    },
    DeleteHost {
        name: String,
    },
    SaveSettings {
        #[serde(rename = "defaultPort")]
        default_port: String,
        #[serde(default, rename = "defaultUsername")]
        default_username: String,
        #[serde(rename = "autoLockSeconds")]
        auto_lock_seconds: u64,
        terminal: String,
        #[serde(rename = "lockOnConnect")]
        lock_on_connect: bool,
    },
    ChangeMaster {
        #[serde(default)]
        current: SecretText,
        next: SecretText,
        confirm: SecretText,
    },
    Connect {
        name: String,
        #[serde(default)]
        master: Option<SecretText>,
        #[serde(default)]
        passphrase: Option<SecretText>,
    },
    Quit,
}

fn default_key_mode() -> String {
    "config".to_owned()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HostItem {
    name: String,
    alias: String,
    hostname: String,
    user: String,
    display_user: String,
    port: Option<u16>,
    auth: Auth,
    has_credential: bool,
    managed: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SettingsPayload {
    default_port: u16,
    default_username: String,
    auto_lock_seconds: u64,
    terminal: String,
    lock_on_connect: bool,
}

#[derive(Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum Event {
    State {
        #[serde(rename = "vaultExists")]
        vault_exists: bool,
        unlocked: bool,
        #[serde(rename = "vaultPath")]
        vault_path: String,
        #[serde(rename = "keyFiles")]
        key_files: Vec<String>,
        settings: SettingsPayload,
        hosts: Vec<HostItem>,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        rekeyed: bool,
    },
    TerminalOptions {
        options: Vec<(&'static str, &'static str)>,
        terminal: &'static str,
    },
    Locked,
    NeedMaster {
        action: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        creating: bool,
        message: String,
    },
    NeedPassphrase {
        name: String,
    },
    Connected,
    Error {
        message: String,
    },
}

fn emit(out: &Arc<Mutex<BufWriter<Stdout>>>, event: &Event) {
    let mut writer = out.lock().unwrap();
    if serde_json::to_writer(&mut *writer, event).is_ok() {
        let _ = writer.write_all(b"\n");
        let _ = writer.flush();
    }
}

fn lifetime_from_seconds(seconds: u64) -> Option<Duration> {
    (seconds > 0).then(|| Duration::from_secs(seconds))
}

fn notify_ssh(message: &str) {
    super::notify_category("SSH", message, "ssh");
    if let Ok(mut sound) = crate::workflows::hardware::start_sound(&["notification".into()]) {
        std::thread::spawn(move || sound.wait());
    }
}

fn make_expire_callback(out: &Arc<Mutex<BufWriter<Stdout>>>) -> Box<dyn FnOnce() + Send> {
    let out = Arc::clone(out);
    Box::new(move || {
        notify_ssh("Vault locked automatically");
        emit(&out, &Event::Locked);
    })
}

fn build_state(
    store: &Store,
    index: &Index,
    session: &Session,
    local_user: &str,
    rekeyed: bool,
) -> Result<Event> {
    let unlocked = session.unlocked();
    let (hosts, key_files) = if unlocked {
        let all = visible(index)?;
        let hosts = all
            .into_iter()
            .map(|(name, host)| {
                let display_user = if host.user.is_empty() {
                    local_user.to_owned()
                } else {
                    host.user.clone()
                };
                HostItem {
                    managed: index.hosts.contains_key(&name),
                    name,
                    alias: host.alias,
                    hostname: host.hostname,
                    user: host.user,
                    display_user,
                    port: host.port,
                    auth: host.auth,
                    has_credential: host.credential.is_some(),
                }
            })
            .collect();
        (hosts, discover_key_files()?)
    } else {
        (Vec::new(), Vec::new())
    };
    Ok(Event::State {
        vault_exists: index.has_vault(),
        unlocked,
        vault_path: store.file_path().display().to_string(),
        key_files,
        settings: SettingsPayload {
            default_port: index.settings.default_port,
            default_username: index.settings.default_username.clone(),
            auto_lock_seconds: index.settings.auto_lock_seconds,
            terminal: index.settings.terminal.clone(),
            lock_on_connect: index.settings.lock_on_connect,
        },
        hosts,
        rekeyed,
    })
}

fn parse_port(raw: &str, required: bool) -> Result<Option<u16>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return if required {
            fail("Enter a valid SSH port (1-65535)")
        } else {
            Ok(None)
        };
    }
    let port = trimmed
        .parse::<u16>()
        .ok()
        .filter(|p| *p != 0)
        .ok_or("Invalid SSH port (use 1-65535)")?;
    Ok(Some(port))
}

struct NeedMaster {
    creating: bool,
    message: &'static str,
}
impl std::fmt::Display for NeedMaster {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message)
    }
}
impl std::fmt::Debug for NeedMaster {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message)
    }
}
impl std::error::Error for NeedMaster {}

#[allow(clippy::too_many_arguments)]
fn apply_save_host(
    store: &mut Store,
    index: &mut Index,
    session: &mut Session,
    out: &Arc<Mutex<BufWriter<Stdout>>>,
    source: Option<String>,
    duplicate: bool,
    name: String,
    hostname: String,
    port_raw: String,
    user: String,
    auth: Auth,
    key_mode: String,
    key_path: String,
    passphrase: SecretText,
    password: SecretText,
    replace_credential: bool,
    master: Option<SecretText>,
    confirm: Option<SecretText>,
) -> Result<()> {
    let all = visible(index)?;
    let name = name.trim().to_owned();
    if name.is_empty()
        || name.chars().any(char::is_control)
        || (all.contains_key(&name) && (duplicate || source.as_deref() != Some(name.as_str())))
    {
        return fail("Choose a unique host name");
    }
    let hostname = hostname.trim().to_owned();
    if !valid_destination(&hostname) {
        return fail("Invalid hostname or IP address");
    }
    let port = parse_port(&port_raw, false)?;
    let user = user.trim().to_owned();
    if !user.is_empty() && !valid_destination(&user) {
        return fail("Invalid SSH username");
    }
    if auth == Auth::Password && user.is_empty() {
        return fail("Password authentication requires a username");
    }

    let old = source.as_deref().and_then(|n| all.get(n));
    let mut host = old.cloned().unwrap_or_default();
    if host.alias.is_empty() {
        host.alias = hostname.clone();
    }
    host.hostname = hostname;
    host.port = port;
    host.user = user;
    host.auth = auth;

    let mut next = index.clone();
    let keep = old.is_some_and(|o| o.auth == host.auth && o.credential.is_some());
    let replace = !keep || replace_credential;
    let lifetime = lifetime_from_seconds(next.settings.auto_lock_seconds);

    let ensure_unlocked = |session: &mut Session,
                           next: &mut Index,
                           master: Option<SecretText>,
                           confirm: Option<SecretText>|
     -> Result<()> {
        if session.unlocked() {
            return Ok(());
        }
        let Some(master) = master.filter(|m| !m.is_empty()) else {
            return Err(NeedMaster {
                creating: !next.has_vault(),
                message: if next.has_vault() {
                    "Enter master password to encrypt credential"
                } else {
                    "Create a master password to encrypt credential"
                },
            }
            .into());
        };
        session.unlock_with_password(
            next,
            master.into_secret(),
            confirm.map(SecretText::into_secret),
            lifetime,
            Some(make_expire_callback(out)),
        )
    };

    if replace {
        host.credential = None;
        match host.auth {
            Auth::Key if key_mode == "config" => {}
            Auth::Password => {
                if password.is_empty() {
                    return fail("Enter an SSH password");
                }
                ensure_unlocked(session, &mut next, master, confirm)?;
                host.credential = Some(session.encrypt(&host, &password.into_secret())?);
            }
            Auth::Key => {
                let raw_key = read_private_key(key_path.trim(), passphrase.into_secret())?;
                ensure_unlocked(session, &mut next, master, confirm)?;
                host.credential = Some(session.encrypt(&host, &raw_key)?);
            }
        }
    } else if let Some(old) = old
        && old.aad()? != host.aad()?
    {
        ensure_unlocked(session, &mut next, master, confirm)?;
        host.credential = Some(session.encrypt(&host, &session.decrypt(old)?)?);
    }

    if let Some(source) = source.as_deref()
        && !duplicate
        && source != name
    {
        next.hosts.remove(source);
        next.hidden.insert(source.into());
    }
    next.hidden.remove(&name);
    next.hosts.insert(name, host);
    store.save(&next)?;
    *index = next;
    Ok(())
}

pub(crate) fn serve() -> Result<()> {
    harden()?;
    rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable)?;
    let (mut store, mut index) = Store::load()?;
    let mut session = Session::default();
    let local_user = env::var("USER").unwrap_or_default();
    let out = Arc::new(Mutex::new(BufWriter::new(io::stdout())));
    emit(
        &out,
        &build_state(&store, &index, &session, &local_user, false)?,
    );

    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let mut line = Zeroizing::new(String::new());
    loop {
        line.zeroize();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: Request = match serde_json::from_str(trimmed) {
            Ok(req) => req,
            Err(err) => {
                emit(
                    &out,
                    &Event::Error {
                        message: format!("Invalid request: {err}"),
                    },
                );
                continue;
            }
        };
        line.zeroize();

        match req {
            Request::TerminalOptions => {
                let options = connection::available_terminals();
                let terminal = connection::preferred_terminal(&index.settings.terminal, &options)
                    .unwrap_or("auto");
                emit(&out, &Event::TerminalOptions { options, terminal });
            }
            Request::Refresh => match Store::load() {
                Ok((fresh_store, fresh_index)) => {
                    store = fresh_store;
                    index = fresh_index;
                    match build_state(&store, &index, &session, &local_user, false) {
                        Ok(state) => emit(&out, &state),
                        Err(e) => emit(
                            &out,
                            &Event::Error {
                                message: e.to_string(),
                            },
                        ),
                    }
                }
                Err(e) => emit(
                    &out,
                    &Event::Error {
                        message: e.to_string(),
                    },
                ),
            },
            Request::Unlock { master, confirm } => {
                let mut next = index.clone();
                let lifetime = lifetime_from_seconds(next.settings.auto_lock_seconds);
                let had_vault = next.has_vault();
                let res = session
                    .unlock_with_password(
                        &mut next,
                        master.into_secret(),
                        confirm.map(SecretText::into_secret),
                        lifetime,
                        Some(make_expire_callback(&out)),
                    )
                    .and_then(|()| {
                        if !had_vault {
                            store.save(&next)?;
                            index = next;
                        }
                        build_state(&store, &index, &session, &local_user, false)
                    });
                match res {
                    Ok(state) => emit(&out, &state),
                    Err(e) => emit(
                        &out,
                        &Event::Error {
                            message: e.to_string(),
                        },
                    ),
                }
            }
            Request::Lock => {
                session.lock();
                match build_state(&store, &index, &session, &local_user, false) {
                    Ok(state) => emit(&out, &state),
                    Err(e) => emit(
                        &out,
                        &Event::Error {
                            message: e.to_string(),
                        },
                    ),
                }
            }
            Request::SaveHost {
                source,
                duplicate,
                name,
                hostname,
                port,
                user,
                auth,
                key_mode,
                key_path,
                passphrase,
                password,
                replace_credential,
                master,
                confirm,
            } => {
                let was_unlocked = session.unlocked();
                let res = apply_save_host(
                    &mut store,
                    &mut index,
                    &mut session,
                    &out,
                    source,
                    duplicate,
                    name,
                    hostname,
                    port,
                    user,
                    auth,
                    key_mode,
                    key_path,
                    passphrase,
                    password,
                    replace_credential,
                    master,
                    confirm,
                );
                match res {
                    Ok(()) => match build_state(&store, &index, &session, &local_user, false) {
                        Ok(state) => emit(&out, &state),
                        Err(e) => emit(
                            &out,
                            &Event::Error {
                                message: e.to_string(),
                            },
                        ),
                    },
                    Err(e) => {
                        if !was_unlocked && !session.unlocked() {
                            session.lock();
                        }
                        if let Some(need) = e.downcast_ref::<NeedMaster>() {
                            emit(
                                &out,
                                &Event::NeedMaster {
                                    action: "save_host".to_owned(),
                                    name: None,
                                    creating: need.creating,
                                    message: need.message.to_owned(),
                                },
                            );
                        } else {
                            emit(
                                &out,
                                &Event::Error {
                                    message: e.to_string(),
                                },
                            );
                        }
                    }
                }
            }
            Request::DeleteHost { name } => {
                let mut next = index.clone();
                next.hosts.remove(&name);
                next.hidden.insert(name);
                let res = store.save(&next).and_then(|()| {
                    index = next;
                    build_state(&store, &index, &session, &local_user, false)
                });
                match res {
                    Ok(state) => emit(&out, &state),
                    Err(e) => emit(
                        &out,
                        &Event::Error {
                            message: e.to_string(),
                        },
                    ),
                }
            }
            Request::SaveSettings {
                default_port,
                default_username,
                auto_lock_seconds,
                terminal,
                lock_on_connect,
            } => {
                let res = (|| -> Result<Event> {
                    let port = parse_port(&default_port, true)?.unwrap_or(22);
                    let user = default_username.trim().to_owned();
                    if !user.is_empty() && !valid_destination(&user) {
                        return fail("Invalid default username");
                    }
                    if auto_lock_seconds > 86_400 {
                        return fail("Invalid auto-lock timeout");
                    }
                    let mut next = index.clone();
                    next.settings.default_port = port;
                    next.settings.default_username = user;
                    next.settings.auto_lock_seconds = auto_lock_seconds;
                    next.settings.terminal = connection::preferred_terminal(
                        &terminal,
                        &connection::available_terminals(),
                    )
                    .unwrap_or("auto")
                    .into();
                    next.settings.lock_on_connect = lock_on_connect;
                    store.save(&next)?;
                    index = next;
                    session.refresh_timer(
                        lifetime_from_seconds(index.settings.auto_lock_seconds),
                        Some(make_expire_callback(&out)),
                    );
                    notify_ssh("Settings saved");
                    build_state(&store, &index, &session, &local_user, false)
                })();
                match res {
                    Ok(state) => emit(&out, &state),
                    Err(e) => emit(
                        &out,
                        &Event::Error {
                            message: e.to_string(),
                        },
                    ),
                }
            }
            Request::ChangeMaster {
                current,
                next,
                confirm,
            } => {
                let mut next_index = index.clone();
                let lifetime = lifetime_from_seconds(next_index.settings.auto_lock_seconds);
                let res = session
                    .rekey(
                        &mut next_index,
                        current.into_secret(),
                        next.into_secret(),
                        confirm.into_secret(),
                        lifetime,
                        Some(make_expire_callback(&out)),
                    )
                    .and_then(|()| {
                        store.save(&next_index)?;
                        index = next_index;
                        notify_ssh("Master password updated");
                        build_state(&store, &index, &session, &local_user, true)
                    });
                match res {
                    Ok(state) => emit(&out, &state),
                    Err(e) => emit(
                        &out,
                        &Event::Error {
                            message: e.to_string(),
                        },
                    ),
                }
            }
            Request::Connect {
                name,
                master,
                passphrase,
            } => {
                let res = (|| -> Result<()> {
                    let all = visible(&index)?;
                    let host = all.get(&name).ok_or("SSH host not found")?;
                    let secret = if host.credential.is_some() {
                        if !session.unlocked() {
                            let Some(master) = master.filter(|m| !m.is_empty()) else {
                                return Err(NeedMaster {
                                    creating: false,
                                    message: "Unlock vault to connect",
                                }
                                .into());
                            };
                            let mut scratch = index.clone();
                            let lifetime = lifetime_from_seconds(index.settings.auto_lock_seconds);
                            session.unlock_with_password(
                                &mut scratch,
                                master.into_secret(),
                                None,
                                lifetime,
                                Some(make_expire_callback(&out)),
                            )?;
                        }
                        Some(session.decrypt(host)?)
                    } else {
                        None
                    };
                    if index.settings.lock_on_connect {
                        session.lock();
                    }
                    let out_launched = Arc::clone(&out);
                    connection::connect(
                        host,
                        index.hosts.contains_key(&name),
                        secret,
                        &index.settings.terminal,
                        passphrase.map(SecretText::into_secret),
                        Some(Box::new(move || emit(&out_launched, &Event::Connected))),
                    )
                })();
                match res {
                    Ok(()) => break,
                    Err(e) if e.is::<connection::NeedPassphrase>() => {
                        emit(&out, &Event::NeedPassphrase { name });
                    }
                    Err(e) => {
                        if let Some(need) = e.downcast_ref::<NeedMaster>() {
                            emit(
                                &out,
                                &Event::NeedMaster {
                                    action: "connect".to_owned(),
                                    name: Some(name),
                                    creating: need.creating,
                                    message: need.message.to_owned(),
                                },
                            );
                        } else {
                            emit(
                                &out,
                                &Event::Error {
                                    message: e.to_string(),
                                },
                            );
                        }
                    }
                }
            }
            Request::Quit => break,
        }
    }
    session.lock();
    Ok(())
}
