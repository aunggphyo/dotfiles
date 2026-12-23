//! Shared SSH operations and the CLI JSON-line transport.
use super::vault::TerminalSettings;
use super::{
    Auth, ConfigWatch, Index, Result, Secret, Session, Store, connection, discover_key_files,
    harden, read_private_key, valid_hostname, valid_username, visible, visible_with_watch,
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
pub(super) struct SecretText(Zeroizing<String>);

impl<'de> Deserialize<'de> for SecretText {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        String::deserialize(deserializer).map(|s| Self(Zeroizing::new(s)))
    }
}

impl SecretText {
    pub(super) fn new(value: &str) -> Self {
        Self(Zeroizing::new(value.to_owned()))
    }

    pub(super) fn into_secret(self) -> Secret {
        Zeroizing::new(self.0.as_bytes().to_vec())
    }
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub(super) enum Request {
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
        #[serde(default)]
        embedded: Option<TerminalSettings>,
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

#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct HostItem {
    pub(super) name: String,
    pub(super) alias: String,
    pub(super) hostname: String,
    pub(super) user: String,
    pub(super) display_user: String,
    pub(super) port: Option<u16>,
    pub(super) auth: Auth,
    pub(super) has_credential: bool,
    pub(super) identity_file: String,
    pub(super) managed: bool,
}

#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SettingsPayload {
    pub(super) default_port: u16,
    pub(super) default_username: String,
    pub(super) auto_lock_seconds: u64,
    pub(super) terminal: String,
    pub(super) lock_on_connect: bool,
    pub(super) embedded: TerminalSettings,
}

#[derive(Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub(super) enum Event {
    State {
        #[serde(rename = "vaultExists")]
        vault_exists: bool,
        unlocked: bool,
        #[serde(rename = "vaultPath")]
        vault_path: String,
        #[serde(rename = "configFiles")]
        config_files: Vec<std::path::PathBuf>,
        #[serde(skip)]
        config_dirs: Vec<std::path::PathBuf>,
        #[serde(rename = "keyFiles")]
        key_files: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        settings: Option<SettingsPayload>,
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
}

type Expiry = Arc<dyn Fn() + Send + Sync>;

fn expire_callback(expiry: &Expiry) -> Option<Box<dyn FnOnce() + Send>> {
    let expiry = expiry.clone();
    Some(Box::new(move || expiry()))
}

fn popup_expiry(out: &Arc<Mutex<BufWriter<Stdout>>>) -> Expiry {
    let out = Arc::clone(out);
    Arc::new(move || {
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
    let (hosts, key_files, watched) = if unlocked {
        let (all, watched) = visible_with_watch(index)?;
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
                    identity_file: host.identity_file,
                }
            })
            .collect();
        let mut files = discover_key_files()?;
        files.extend(index.identities.iter().cloned());
        files.sort();
        files.dedup();
        (hosts, files, watched)
    } else {
        (Vec::new(), Vec::new(), ConfigWatch::default())
    };
    Ok(Event::State {
        vault_exists: index.has_vault(),
        unlocked,
        vault_path: store.file_path().display().to_string(),
        key_files,
        config_files: watched.files.into_iter().collect(),
        config_dirs: watched.directories.into_iter().collect(),
        settings: unlocked.then(|| SettingsPayload {
            default_port: index.settings.default_port,
            default_username: index.settings.default_username.clone(),
            auto_lock_seconds: index.settings.auto_lock_seconds,
            terminal: index.settings.terminal.clone(),
            // Legacy protocol clients still read this field. SSH never locks the vault.
            lock_on_connect: false,
            embedded: index.settings.embedded.clone(),
        }),
        hosts,
        rekeyed,
    })
}

pub(super) fn parse_port(raw: &str, required: bool) -> Result<Option<u16>> {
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

#[derive(Debug)]
pub(super) struct VaultLocked;

impl std::fmt::Display for VaultLocked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Unlock the vault first")
    }
}

impl std::error::Error for VaultLocked {}

pub(super) struct NeedMaster {
    pub(super) creating: bool,
    pub(super) message: &'static str,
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
    session: &Session,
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
    if !valid_hostname(&hostname) {
        return fail("Invalid hostname or IP address");
    }
    let port = parse_port(&port_raw, false)?;
    let user = user.trim().to_owned();
    if !user.is_empty() && !valid_username(&user) {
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
    if source.is_some() && old.is_none() {
        return fail("The original host was removed");
    }
    if host.auth == Auth::Password || key_mode == "import" {
        host.identity_file.clear();
    } else if key_mode == "file" {
        let path = crate::common::absolute(key_path.trim())?;
        if !path.is_file() {
            return fail("Select an existing SSH identity file");
        }
        host.identity_file = path.to_str().ok_or("Invalid SSH identity path")?.into();
    } else {
        host.identity_file.clear();
    }
    let keep = old.is_some_and(|o| o.auth == host.auth && o.credential.is_some());
    let replace = !keep || replace_credential;
    if replace {
        host.credential = None;
        match host.auth {
            Auth::Key if matches!(key_mode.as_str(), "config" | "file") => {}
            Auth::Password => {
                if password.is_empty() {
                    return fail("Enter an SSH password");
                }
                host.credential = Some(session.encrypt(&host, &password.into_secret())?);
            }
            Auth::Key => {
                let raw_key = read_private_key(key_path.trim(), passphrase.into_secret())?;
                host.credential = Some(session.encrypt(&host, &raw_key)?);
            }
        }
    } else if let Some(old) = old
        && old.aad()? != host.aad()?
    {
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
    if !session.unlocked() {
        return Err(VaultLocked.into());
    }
    store.save(&next)?;
    *index = next;
    Ok(())
}

pub(super) struct Backend {
    store: Store,
    index: Index,
    pub(super) session: Session,
    local_user: String,
    expiry: Expiry,
}

pub(super) struct Connection {
    host: super::Host,
    managed: bool,
    secret: Option<Secret>,
    terminal: String,
    passphrase: Option<Secret>,
}

impl Connection {
    pub(super) fn prepare_embedded(self) -> Result<connection::Embedded> {
        connection::Embedded::new(&self.host, self.managed, self.secret, self.passphrase)
    }

    fn launch(self, on_launched: Box<dyn FnOnce() + Send>) -> Result<()> {
        connection::connect(
            &self.host,
            self.managed,
            self.secret,
            &self.terminal,
            self.passphrase,
            Some(on_launched),
        )
    }
}

// Keep encrypted connection handshakes alive if the GTK window closes.
#[derive(Serialize, Deserialize)]
struct ConnectionHeader {
    host: super::Host,
    managed: bool,
    terminal: String,
    secret_len: usize,
    passphrase_len: usize,
}

#[derive(Serialize, Deserialize)]
enum LaunchStatus {
    Ready,
    Passphrase,
    Failed(String),
}

const MAX_WIRE_SECRET: usize = 2 * 1024 * 1024;

impl Connection {
    pub(super) fn launch_independent(self, on_launched: Box<dyn FnOnce() + Send>) -> Result<()> {
        let Some(secret) = self.secret.as_ref() else {
            return self.launch(on_launched);
        };
        let mut guard = super::ChildGuard(Some(
            std::process::Command::new(env::current_exe()?)
                .arg("__ssh-connect")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn()?,
        ));
        let child = guard.0.as_mut().expect("SSH connection helper");
        let mut input = child.stdin.take().expect("SSH connection pipe");
        let header = ConnectionHeader {
            host: self.host,
            managed: self.managed,
            terminal: self.terminal,
            secret_len: secret.len(),
            passphrase_len: self.passphrase.as_ref().map_or(0, |pass| pass.len()),
        };
        if header.secret_len > MAX_WIRE_SECRET || header.passphrase_len > MAX_WIRE_SECRET {
            return fail("SSH credential exceeds the size limit");
        }
        serde_json::to_writer(&mut input, &header)?;
        input.write_all(b"\n")?;
        input.write_all(secret)?;
        if let Some(passphrase) = &self.passphrase {
            input.write_all(passphrase)?;
        }
        drop(input);
        drop(self.secret);
        drop(self.passphrase);
        let mut line = String::new();
        io::BufReader::new(child.stdout.take().expect("SSH status pipe")).read_line(&mut line)?;
        let status = serde_json::from_str(&line).map_err(|_| "SSH connection helper stopped")?;
        if matches!(status, LaunchStatus::Ready) {
            on_launched();
        }
        child.wait()?;
        match status {
            LaunchStatus::Ready => Ok(()),
            LaunchStatus::Passphrase => Err(connection::NeedPassphrase.into()),
            LaunchStatus::Failed(message) => fail(message),
        }
    }
}

fn write_launch_status(status: LaunchStatus) {
    let mut output = io::stdout().lock();
    if serde_json::to_writer(&mut output, &status).is_ok() {
        let _ = output.write_all(b"\n");
        let _ = output.flush();
    }
}

pub(crate) fn serve_connection() -> Result<()> {
    use std::io::Read;
    harden()?;
    rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable)?;
    let mut reader = io::stdin().lock();
    let mut line = String::new();
    (&mut reader)
        .take(MAX_WIRE_SECRET as u64)
        .read_line(&mut line)?;
    let header: ConnectionHeader = serde_json::from_str(&line)?;
    if header.secret_len == 0
        || header.secret_len > MAX_WIRE_SECRET
        || header.passphrase_len > MAX_WIRE_SECRET
    {
        return fail("Invalid SSH connection request");
    }
    let mut secret = Secret::new(vec![0; header.secret_len]);
    let mut passphrase = Secret::new(vec![0; header.passphrase_len]);
    reader.read_exact(&mut secret)?;
    reader.read_exact(&mut passphrase)?;
    drop(reader);
    let job = Connection {
        host: header.host,
        managed: header.managed,
        terminal: header.terminal,
        secret: Some(secret),
        passphrase: (!passphrase.is_empty()).then_some(passphrase),
    };
    if let Err(error) = job.launch(Box::new(|| write_launch_status(LaunchStatus::Ready))) {
        write_launch_status(if error.is::<connection::NeedPassphrase>() {
            LaunchStatus::Passphrase
        } else {
            LaunchStatus::Failed(error.to_string())
        });
    }
    Ok(())
}

impl Backend {
    pub(super) fn new(expiry: Expiry) -> Result<Self> {
        let (store, index) = Store::load()?;
        Ok(Self {
            store,
            index,
            session: Session::default(),
            local_user: env::var("USER").unwrap_or_default(),
            expiry,
        })
    }

    pub(super) fn state(&self, rekeyed: bool) -> Result<Event> {
        build_state(
            &self.store,
            &self.index,
            &self.session,
            &self.local_user,
            rekeyed,
        )
    }

    pub(super) fn activity(&self) -> super::vault::Activity {
        self.session.activity()
    }

    fn sync_timeout(&mut self, next: &Index) {
        if next.settings.auto_lock_seconds != self.index.settings.auto_lock_seconds {
            self.session.refresh_timer(
                lifetime_from_seconds(next.settings.auto_lock_seconds),
                expire_callback(&self.expiry),
            );
        }
    }

    pub(super) fn set_timeout(&mut self, seconds: u64) -> Result<Event> {
        if seconds > 86_400 {
            return fail("Invalid auto-lock timeout");
        }
        let mut next = self.index.clone();
        next.settings.auto_lock_seconds = seconds;
        self.commit(next)?;
        self.state(false)
    }

    pub(super) fn refresh(&mut self) -> Result<()> {
        let (store, index) = Store::load()?;
        if !self.index.same_vault(&index) {
            self.session.lock();
        }
        self.sync_timeout(&index);
        self.store = store;
        self.index = index;
        Ok(())
    }

    pub(super) fn require_unlocked(&self) -> Result<()> {
        if self.session.unlocked() {
            Ok(())
        } else {
            Err(VaultLocked.into())
        }
    }

    pub(super) fn index(&self) -> Result<&Index> {
        self.require_unlocked()?;
        Ok(&self.index)
    }

    pub(super) fn commit(&mut self, next: Index) -> Result<()> {
        self.require_unlocked()?;
        self.store.save(&next)?;
        self.sync_timeout(&next);
        self.index = next;
        Ok(())
    }

    // Only the standalone JSON protocol accepts a master password on connect.
    fn prepare_cli_connect(
        &mut self,
        name: &str,
        master: Option<SecretText>,
        passphrase: Option<SecretText>,
    ) -> Result<Connection> {
        self.refresh()?;
        if !self.session.unlocked() {
            if !self.index.has_vault() {
                return Err(VaultLocked.into());
            }
            let Some(master) = master.filter(|value| !value.is_empty()) else {
                return Err(NeedMaster {
                    creating: false,
                    message: "Unlock vault to connect",
                }
                .into());
            };
            self.unlock(master, None)?;
        }
        self.connection(name, passphrase)
    }

    pub(super) fn prepare_connect(
        &mut self,
        name: &str,
        passphrase: Option<SecretText>,
    ) -> Result<Connection> {
        self.refresh()?;
        self.connection(name, passphrase)
    }

    fn connection(&self, name: &str, passphrase: Option<SecretText>) -> Result<Connection> {
        let mut all = visible(self.index()?)?;
        let host = all.remove(name).ok_or("SSH host not found")?;
        let secret = host
            .credential
            .as_ref()
            .map(|_| self.session.decrypt(&host))
            .transpose()?;
        Ok(Connection {
            host,
            managed: self.index.hosts.contains_key(name),
            secret,
            terminal: self.index.settings.terminal.clone(),
            passphrase: passphrase.map(SecretText::into_secret),
        })
    }

    fn unlock(&mut self, master: SecretText, confirm: Option<SecretText>) -> Result<()> {
        self.refresh()?;
        let mut next = self.index.clone();
        let lifetime = lifetime_from_seconds(next.settings.auto_lock_seconds);
        self.session.unlock_with_password(
            &mut next,
            master.into_secret(),
            confirm.map(SecretText::into_secret),
            lifetime,
            expire_callback(&self.expiry),
        )?;
        if !self.index.has_vault() {
            if let Err(error) = self.commit(next) {
                self.session.lock();
                return Err(error);
            }
        }
        Ok(())
    }

    pub(super) fn manage(&mut self, req: Request) -> Result<Event> {
        if !matches!(
            req,
            Request::Refresh | Request::Unlock { .. } | Request::Lock
        ) {
            self.refresh()?;
            self.require_unlocked()?;
        }
        match req {
            Request::Refresh => self.refresh()?,
            Request::TerminalOptions => {
                let options = connection::available_terminals();
                let terminal =
                    connection::preferred_terminal(&self.index.settings.terminal, &options)
                        .unwrap_or("auto");
                return Ok(Event::TerminalOptions { options, terminal });
            }
            Request::Unlock { master, confirm } => self.unlock(master, confirm)?,
            Request::Lock => self.session.lock(),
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
            } => {
                apply_save_host(
                    &mut self.store,
                    &mut self.index,
                    &self.session,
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
                )?;
            }
            Request::DeleteHost { name } => {
                let mut next = self.index.clone();
                next.hosts.remove(&name);
                next.hidden.insert(name);
                self.commit(next)?;
            }
            Request::SaveSettings {
                default_port,
                default_username,
                auto_lock_seconds,
                terminal,
                embedded,
            } => {
                let port = parse_port(&default_port, true)?.unwrap_or(22);
                let user = default_username.trim().to_owned();
                if !user.is_empty() && !valid_username(&user) {
                    return fail("Invalid default username");
                }
                if auto_lock_seconds > 86_400 {
                    return fail("Invalid auto-lock timeout");
                }
                let mut next = self.index.clone();
                next.settings.default_port = port;
                next.settings.default_username = user;
                next.settings.auto_lock_seconds = auto_lock_seconds;
                next.settings.terminal =
                    connection::preferred_terminal(&terminal, &connection::available_terminals())
                        .unwrap_or("auto")
                        .into();
                if let Some(embedded) = embedded {
                    if !embedded.valid() {
                        return fail("Invalid embedded terminal settings");
                    }
                    next.settings.embedded = embedded;
                }
                self.commit(next)?;
            }
            Request::ChangeMaster {
                current,
                next,
                confirm,
            } => {
                let mut next_index = self.index.clone();
                let lifetime = lifetime_from_seconds(next_index.settings.auto_lock_seconds);
                self.session.rekey(
                    &mut next_index,
                    current.into_secret(),
                    next.into_secret(),
                    confirm.into_secret(),
                    lifetime,
                    expire_callback(&self.expiry),
                )?;
                if let Err(error) = self.commit(next_index) {
                    self.session.lock();
                    return Err(error);
                }
                return self.state(true);
            }
            Request::Connect { .. } | Request::Quit => {
                return fail("Expected a management request");
            }
        }
        self.state(false)
    }
}

pub(crate) fn serve() -> Result<()> {
    harden()?;
    rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable)?;
    let out = Arc::new(Mutex::new(BufWriter::new(io::stdout())));
    let mut backend = Backend::new(popup_expiry(&out))?;
    emit(&out, &backend.state(false)?);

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

        let (result, action, name) = match req {
            Request::Quit => break,
            Request::Connect {
                name,
                master,
                passphrase,
            } => {
                let child_out = out.clone();
                let result = backend
                    .prepare_cli_connect(&name, master, passphrase)
                    .and_then(|connection| {
                        connection.launch(Box::new(move || {
                            emit(&child_out, &Event::Connected);
                        }))
                    });
                match result {
                    Ok(()) => break,
                    Err(e) if e.is::<connection::NeedPassphrase>() => {
                        emit(&out, &Event::NeedPassphrase { name });
                        continue;
                    }
                    Err(e) => (Err(e), "connect", Some(name)),
                }
            }
            req => {
                let feedback = match &req {
                    Request::SaveSettings { .. } => Some("Settings saved"),
                    Request::ChangeMaster { .. } => Some("Master password updated"),
                    _ => None,
                };
                let result = backend.manage(req);
                if result.is_ok()
                    && let Some(text) = feedback
                {
                    notify_ssh(text);
                }
                (result, "save_host", None)
            }
        };
        let event = match result {
            Ok(event) => event,
            Err(e) => match e.downcast_ref::<NeedMaster>() {
                Some(need) => Event::NeedMaster {
                    action: action.into(),
                    name,
                    creating: need.creating,
                    message: need.message.into(),
                },
                None => Event::Error {
                    message: e.to_string(),
                },
            },
        };
        emit(&out, &event);
    }
    backend.session.lock();
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "requires an empty isolated SSH Manager test home"]
fn connections_share_one_unlock_until_manual_lock() {
    assert_eq!(
        env::var("HOME").unwrap(),
        env::var("ARCH_SSH_GUI_FIXTURE").unwrap()
    );
    let mut backend = Backend::new(Arc::new(|| {})).unwrap();
    assert!(!backend.index.has_vault());
    backend
        .unlock(
            SecretText::new("fixture-master"),
            Some(SecretText::new("fixture-master")),
        )
        .unwrap();
    let activity = backend.activity();
    backend
        .manage(
            serde_json::from_value(serde_json::json!({
                "op":"save_host", "name":"test", "hostname":"example.test",
                "user":"fixture", "auth":"password", "password":"fixture-ssh"
            }))
            .unwrap(),
        )
        .unwrap();
    for _ in 0..2 {
        let mut plan = backend
            .prepare_connect("test", None)
            .unwrap()
            .prepare_embedded()
            .unwrap();
        assert!(plan.password_fd().is_some());
        plan.authenticated();
        assert!(plan.password_fd().is_none());
        drop(plan);
        assert!(activity.unlocked());
    }
    backend.manage(Request::Lock).unwrap();
    assert!(!activity.unlocked());
    assert!(matches!(backend.prepare_connect("test", None), Err(err) if err.is::<VaultLocked>()));
}
