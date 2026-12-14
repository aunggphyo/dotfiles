//! The JSON index is readable while locked. Each credential is authenticated
//! against its SSH destination and authentication method.
pub(super) mod backup;
use super::Host;
use crate::common::{Result, fail};
use argon2::{Algorithm, Argon2, Block, Params, Version};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit, Payload},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Write,
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

pub type Secret = Zeroizing<Vec<u8>>;
type Key = Zeroizing<[u8; 32]>;
const CHECK: &[u8] = b"arch ssh vault v1";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum ConnectionMode {
    #[default]
    Embedded,
    External,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum TerminalCursor {
    #[default]
    Block,
    Ibeam,
    Underline,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct TerminalSettings {
    pub mode: ConnectionMode,
    pub font_size: Option<u16>,
    pub scrollback: u32,
    pub cursor: TerminalCursor,
    pub confirm_close: bool,
    pub copy_selection: bool,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            mode: ConnectionMode::Embedded,
            font_size: None,
            scrollback: 10_000,
            cursor: TerminalCursor::Block,
            confirm_close: true,
            copy_selection: false,
        }
    }
}

impl TerminalSettings {
    pub fn valid(&self) -> bool {
        self.font_size.is_none_or(|size| (6..=36).contains(&size))
            && (100..=100_000).contains(&self.scrollback)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub default_port: u16,
    pub default_username: String,
    pub auto_lock_seconds: u64,
    pub terminal: String,
    pub lock_on_connect: bool,
    pub embedded: TerminalSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_port: 22,
            default_username: String::new(),
            auto_lock_seconds: 300,
            terminal: "auto".into(),
            lock_on_connect: true,
            embedded: TerminalSettings::default(),
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Sealed {
    nonce: [u8; 24],
    bytes: Vec<u8>,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Header {
    salt: [u8; 16],
    check: Sealed,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Index {
    header: Option<Header>,
    #[serde(default)]
    pub settings: Settings,
    pub hosts: BTreeMap<String, Host>,
    pub hidden: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub identities: BTreeSet<String>,
}
impl Index {
    pub fn same_vault(&self, other: &Self) -> bool {
        self.header == other.header
    }
    pub fn has_vault(&self) -> bool {
        self.header.is_some()
    }
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| "OS random source unavailable")?;
    Ok(bytes)
}

fn derive(password: &[u8], salt: &[u8; 16]) -> Result<Box<Key>> {
    let params = Params::new(65536, 3, 1, Some(32)).map_err(|_| "Invalid vault parameters")?;
    let mut memory = Zeroizing::new(vec![Block::default(); params.block_count()]);
    let mut key = Box::new(Zeroizing::new([0; 32]));
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into_with_memory(
            password,
            salt,
            key.as_mut().as_mut(),
            memory.as_mut_slice(),
        )
        .map_err(|_| "Vault key derivation failed")?;
    Ok(key)
}

fn seal(key: &Key, aad: &[u8], msg: &[u8]) -> Result<Sealed> {
    let nonce = random()?;
    let bytes = XChaCha20Poly1305::new((&**key).into())
        .encrypt(XNonce::from_slice(&nonce), Payload { msg, aad })
        .map_err(|_| "Vault encryption failed")?;
    Ok(Sealed { nonce, bytes })
}
fn open(key: &Key, aad: &[u8], value: &Sealed) -> Result<Secret> {
    XChaCha20Poly1305::new((&**key).into())
        .decrypt(
            XNonce::from_slice(&value.nonce),
            Payload {
                msg: &value.bytes,
                aad,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| "Master password or vault authentication failed".into())
}

struct Idle {
    last: Instant,
    limit: Option<Duration>,
}

impl Idle {
    fn remaining(&self, now: Instant) -> Option<Duration> {
        self.limit
            .map(|limit| limit.saturating_sub(now.duration_since(self.last)))
    }

    fn expired(&self, now: Instant) -> bool {
        self.remaining(now) == Some(Duration::ZERO)
    }

    fn record(&mut self, now: Instant) {
        // A delayed worker must never let late input resurrect an expired key.
        if !self.expired(now) {
            self.last = now;
        }
    }
}

struct CachedKey {
    key: Box<Key>,
    idle: Idle,
    wake: Option<std::sync::mpsc::SyncSender<()>>,
}

// GTK can update the current deadline without acquiring the backend lock or
// extending the lifetime of a key. Each unlock owns a distinct slot.
#[derive(Default, Clone)]
pub(super) struct Activity(std::sync::Weak<Mutex<Option<CachedKey>>>);

impl Activity {
    pub(super) fn record(&self) {
        if let Some(slot) = self.0.upgrade()
            && let Some(cache) = slot.lock().unwrap().as_mut()
        {
            cache.idle.record(Instant::now());
        }
    }

    pub(super) fn unlocked(&self) -> bool {
        self.0.upgrade().is_some_and(|slot| {
            slot.lock()
                .unwrap()
                .as_ref()
                .is_some_and(|cache| !cache.idle.expired(Instant::now()))
        })
    }
}

#[derive(Default)]
pub struct Session {
    key: Arc<Mutex<Option<CachedKey>>>,
}
impl Session {
    pub(super) fn activity(&self) -> Activity {
        Activity(Arc::downgrade(&self.key))
    }

    pub fn unlocked(&self) -> bool {
        self.activity().unlocked()
    }
    pub fn lock(&mut self) {
        self.key.lock().unwrap().take();
    }
    // An SSH launch may outlive this caller or a subsequent unlock. Drop only
    // the key from the session that authorized the connection.
    pub fn lock_on_launch(&self) -> impl FnOnce() -> bool + Send + 'static {
        let slot = Arc::downgrade(&self.key);
        move || {
            slot.upgrade()
                .is_some_and(|slot| slot.lock().unwrap().take().is_some())
        }
    }

    pub fn unlock_with_password(
        &mut self,
        index: &mut Index,
        pass: Secret,
        confirm: Option<Secret>,
        lifetime: Option<Duration>,
        on_expire: Option<Box<dyn FnOnce() + Send>>,
    ) -> Result<()> {
        if self.unlocked() {
            return Ok(());
        }
        if pass.is_empty() {
            return fail("Enter a master password");
        }
        let salt = match &index.header {
            Some(h) => h.salt,
            None => {
                if confirm.as_ref() != Some(&pass) {
                    return fail("Master passwords differ");
                }
                random()?
            }
        };
        let key = derive(&pass, &salt)?;
        drop(pass);
        drop(confirm);
        if let Some(h) = &index.header {
            open(&key, CHECK, &h.check)?;
        } else {
            index.header = Some(Header {
                salt,
                check: seal(&key, CHECK, b"")?,
            });
        }
        self.cache(key, lifetime, on_expire);
        Ok(())
    }
    pub fn rekey(
        &mut self,
        index: &mut Index,
        current: Secret,
        next: Secret,
        confirm: Secret,
        lifetime: Option<Duration>,
        on_expire: Option<Box<dyn FnOnce() + Send>>,
    ) -> Result<()> {
        if next.is_empty() {
            return fail("Enter a new master password");
        }
        if next != confirm {
            return fail("Master passwords differ");
        }
        let old_key = if let Some(h) = &index.header {
            if current.is_empty() {
                return fail("Enter the current master password");
            }
            let key = derive(&current, &h.salt)?;
            open(&key, CHECK, &h.check)?;
            Some(key)
        } else {
            None
        };
        drop(current);
        let salt = random()?;
        let new_key = derive(&next, &salt)?;
        drop(next);
        drop(confirm);
        let had_vault = old_key.is_some();
        if let Some(old_key) = old_key {
            for host in index.hosts.values_mut() {
                if let Some(sealed) = &host.credential {
                    let aad = host.aad()?;
                    let plain = open(&old_key, &aad, sealed)?;
                    host.credential = Some(seal(&new_key, &aad, &plain)?);
                }
            }
        }
        index.header = Some(Header {
            salt,
            check: seal(&new_key, CHECK, b"")?,
        });
        if self.unlocked() || !had_vault {
            self.cache(new_key, lifetime, on_expire);
        }
        Ok(())
    }
    fn cache(
        &mut self,
        key: Box<Key>,
        lifetime: Option<Duration>,
        on_expire: Option<Box<dyn FnOnce() + Send>>,
    ) {
        self.lock();
        self.key = Arc::new(Mutex::new(Some(CachedKey {
            key,
            idle: Idle {
                last: Instant::now(),
                limit: None,
            },
            wake: None,
        })));
        self.refresh_timer(lifetime, on_expire);
    }

    pub fn refresh_timer(
        &mut self,
        lifetime: Option<Duration>,
        on_expire: Option<Box<dyn FnOnce() + Send>>,
    ) {
        let mut guard = self.key.lock().unwrap();
        let Some(cache) = guard.as_mut() else { return };
        if cache.idle.expired(Instant::now()) || cache.idle.limit == lifetime {
            return;
        }
        cache.idle.limit = lifetime;
        if let Some(wake) = &cache.wake {
            // Coalesce preference changes. Ordinary input only extends the
            // deadline, so it never needs to wake or restart the sleeper.
            let _ = wake.try_send(());
            return;
        }
        let (wake, timer) = std::sync::mpsc::sync_channel(1);
        cache.wake = Some(wake);
        let slot = Arc::downgrade(&self.key);
        std::thread::spawn(move || {
            loop {
                let remaining = {
                    let Some(slot) = slot.upgrade() else { return };
                    let mut guard = slot.lock().unwrap();
                    let Some(cache) = guard.as_ref() else { return };
                    let remaining = cache.idle.remaining(Instant::now());
                    if remaining == Some(Duration::ZERO) {
                        guard.take();
                        drop(guard);
                        if let Some(cb) = on_expire {
                            cb();
                        }
                        return;
                    }
                    remaining
                };
                // Manual lock and lock-on-connect drop the sender immediately.
                match remaining {
                    Some(wait) => {
                        if matches!(
                            timer.recv_timeout(wait),
                            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
                        ) {
                            return;
                        }
                    }
                    None => {
                        if timer.recv().is_err() {
                            return;
                        }
                    }
                }
            }
        });
    }
    fn valid_key(slot: &Option<CachedKey>) -> Result<&Key> {
        Ok(slot
            .as_ref()
            .filter(|cache| !cache.idle.expired(Instant::now()))
            .ok_or("Vault has locked")?
            .key
            .as_ref())
    }
    pub fn encrypt(&self, host: &Host, msg: &[u8]) -> Result<Sealed> {
        let slot = self.key.lock().unwrap();
        seal(Self::valid_key(&slot)?, &host.aad()?, msg)
    }
    pub fn decrypt(&self, host: &Host) -> Result<Secret> {
        let slot = self.key.lock().unwrap();
        open(
            Self::valid_key(&slot)?,
            &host.aad()?,
            host.credential.as_ref().ok_or("Missing credential")?,
        )
    }
}

pub struct Store {
    dir: PathBuf,
    previous: Option<Vec<u8>>,
}
impl Store {
    pub fn file_path(&self) -> PathBuf {
        self.dir.join("hosts-v1.json")
    }
    pub fn load() -> Result<(Self, Index)> {
        let base = super::env_path("XDG_DATA_HOME")
            .filter(|p| p.is_absolute())
            .unwrap_or(crate::common::home()?.join(".local/share"));
        let dir = crate::common::absolute(base.to_str().ok_or("Invalid XDG data path")?)?
            .join("arch-ssh");
        // Also resolve existing ancestors when the XDG directory is new.
        let ancestor = dir
            .ancestors()
            .find(|p| p.exists())
            .ok_or("Invalid XDG data directory")?;
        let resolved = ancestor.canonicalize()?.join(dir.strip_prefix(ancestor)?);
        for repo in [
            crate::common::repo(),
            PathBuf::from(env!("CARGO_MANIFEST_DIR")),
        ] {
            if repo.canonicalize().is_ok_and(|r| resolved.starts_with(r)) {
                return fail("Choose an XDG data directory outside the dotfiles repository");
            }
        }
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
        let meta = fs::symlink_metadata(&dir)?;
        if !meta.is_dir() || meta.uid() != rustix::process::getuid().as_raw() {
            return fail("Unsafe SSH vault directory");
        }
        if meta.mode() & 0o7777 != 0o700 {
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
        }
        let previous = Self::read(&dir)?;
        let index = previous
            .as_deref()
            .map(serde_json::from_slice)
            .transpose()?
            .unwrap_or_default();
        Ok((Self { dir, previous }, index))
    }
    fn read(dir: &Path) -> Result<Option<Vec<u8>>> {
        let file = File::options()
            .read(true)
            .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
            .open(dir.join("hosts-v1.json"));
        let mut file = match file {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            other => other?,
        };
        let meta = file.metadata()?;
        if !meta.is_file() || meta.uid() != rustix::process::getuid().as_raw() || meta.nlink() != 1
        {
            return fail("Unsafe SSH vault file");
        }
        if meta.mode() & 0o7777 != 0o600 {
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        let mut bytes = vec![];
        std::io::Read::read_to_end(&mut file, &mut bytes)?;
        Ok(Some(bytes))
    }
    pub fn save(&mut self, index: &Index) -> Result<()> {
        let guard = File::open(&self.dir)?;
        guard.lock()?;
        if self.previous != Self::read(&self.dir)? {
            return fail("SSH storage changed in another window. Refresh and retry.");
        }
        let data = serde_json::to_vec(index)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.dir)?;
        file.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))?;
        file.write_all(&data)?;
        file.as_file().sync_all()?;
        file.persist(self.dir.join("hosts-v1.json"))?;
        guard.sync_all()?;
        self.previous = Some(data);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypted_credentials_authenticate_destination_nonce_and_contents() {
        let key = Zeroizing::new([17; 32]);
        let mut host = Host {
            alias: "prod".into(),
            hostname: "localhost".into(),
            user: "user".into(),
            ..Host::default()
        };
        let aad = host.aad().unwrap();
        let mut record = seal(&key, &aad, b"fixture").unwrap();
        assert_eq!(&**open(&key, &aad, &record).unwrap(), b"fixture");
        assert_ne!(record.nonce, seal(&key, &aad, b"fixture").unwrap().nonce);
        assert!(open(&Zeroizing::new([18; 32]), &aad, &record).is_err());
        host.port = Some(2222);
        assert!(open(&key, &host.aad().unwrap(), &record).is_err());
        record.bytes[0] ^= 1;
        assert!(open(&key, &aad, &record).is_err());
    }

    #[test]
    fn inactivity_requires_a_full_quiet_interval() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut idle = Idle {
            last: start,
            limit: Some(Duration::from_secs(900)),
        };
        assert!(!idle.expired(at(899)));
        assert!(idle.expired(at(900)));
        for second in [899, 1798, 2697] {
            idle.record(at(second));
            assert_eq!(
                idle.remaining(at(second + 1)),
                Some(Duration::from_secs(899))
            );
        }
        assert!(!idle.expired(at(3597) - Duration::from_nanos(1)));
        idle.record(at(3597));
        assert!(idle.expired(at(3597)));
        assert_eq!(idle.last, at(2697));
    }

    #[test]
    fn changing_timeout_retains_the_last_input() {
        let start = Instant::now();
        let mut idle = Idle {
            last: start,
            limit: None,
        };
        idle.record(start + Duration::from_secs(100));
        let now = start + Duration::from_secs(170);
        for seconds in [900_u64, 300, 60] {
            idle.limit = Some(Duration::from_secs(seconds));
            assert_eq!(
                idle.remaining(now),
                Some(Duration::from_secs(seconds.saturating_sub(70)))
            );
        }
        idle.limit = None;
        assert_eq!(idle.remaining(now + Duration::from_secs(86400)), None);
    }

    #[test]
    fn obsolete_activity_and_launch_cannot_affect_reunlock() {
        let mut session = Session::default();
        let key = || Box::new(Zeroizing::new([1; 32]));
        for _ in 0..3 {
            let (tx, rx) = std::sync::mpsc::channel();
            session.cache(
                key(),
                Some(Duration::from_secs(900)),
                Some(Box::new(move || tx.send(()).unwrap())),
            );
            let previous = session.activity();
            let on_launch = session.lock_on_launch();
            session.lock();
            session.cache(key(), None, None);
            previous.record();
            assert!(!previous.unlocked());
            assert!(!on_launch());
            assert!(matches!(
                rx.recv_timeout(Duration::from_secs(2)),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
            ));
            assert!(session.unlocked());
            assert!(session.lock_on_launch()());
            assert!(!session.unlocked());
        }
    }

    #[test]
    fn sleeper_rechecks_input_and_shortened_timeout() {
        let mut session = Session::default();
        let (tx, rx) = std::sync::mpsc::channel();
        session.cache(
            Box::new(Zeroizing::new([1; 32])),
            Some(Duration::from_secs(900)),
            Some(Box::new(move || tx.send(()).unwrap())),
        );
        session.refresh_timer(None, None);
        session.key.lock().unwrap().as_mut().unwrap().idle.last =
            Instant::now() - Duration::from_secs(901);
        assert!(session.unlocked());
        session.activity().record();
        session.refresh_timer(Some(Duration::from_secs(300)), None);
        assert!(session.unlocked());
        session.key.lock().unwrap().as_mut().unwrap().idle.last =
            Instant::now() - Duration::from_secs(61);
        session.refresh_timer(Some(Duration::from_secs(60)), None);
        session.activity().record();
        assert!(!session.unlocked());
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(session.key.lock().unwrap().is_none());
    }

    #[test]
    fn cached_key_expires_while_the_popup_is_idle() {
        let mut session = Session::default();
        session.cache(
            Box::new(Zeroizing::new([1; 32])),
            Some(Duration::from_millis(15)),
            None,
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while session.unlocked() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(session.encrypt(&Host::default(), b"fixture").is_err());
    }

    #[test]
    fn rekey_reencrypts_all_credentials_and_rejects_old_password() {
        let mut index = Index::default();
        let mut session = Session::default();
        session
            .unlock_with_password(
                &mut index,
                Zeroizing::new(b"old-master".to_vec()),
                Some(Zeroizing::new(b"old-master".to_vec())),
                None,
                None,
            )
            .unwrap();
        let mut host = Host {
            alias: "prod".into(),
            hostname: "10.0.0.1".into(),
            user: "deploy".into(),
            port: Some(22),
            auth: super::super::Auth::Password,
            credential: None,
            identity_file: String::new(),
        };
        host.credential = Some(session.encrypt(&host, b"s3cr3t").unwrap());
        index.hosts.insert("prod".into(), host);

        session
            .rekey(
                &mut index,
                Zeroizing::new(b"old-master".to_vec()),
                Zeroizing::new(b"new-master".to_vec()),
                Zeroizing::new(b"new-master".to_vec()),
                None,
                None,
            )
            .unwrap();
        assert_eq!(&**session.decrypt(&index.hosts["prod"]).unwrap(), b"s3cr3t");

        session.lock();
        assert!(
            session
                .unlock_with_password(
                    &mut index,
                    Zeroizing::new(b"old-master".to_vec()),
                    None,
                    None,
                    None
                )
                .is_err()
        );
        session
            .unlock_with_password(
                &mut index,
                Zeroizing::new(b"new-master".to_vec()),
                None,
                None,
                None,
            )
            .unwrap();
        assert_eq!(&**session.decrypt(&index.hosts["prod"]).unwrap(), b"s3cr3t");
    }

    #[test]
    fn legacy_index_without_settings_defaults_to_port_22() {
        let legacy: Index =
            serde_json::from_str(r#"{"header":null,"hosts":{},"hidden":[]}"#).unwrap();
        assert_eq!(legacy.settings, Settings::default());
        assert_eq!(legacy.settings.default_port, 22);
        assert_eq!(legacy.settings.auto_lock_seconds, 300);
        assert!(legacy.settings.lock_on_connect);
    }

    #[test]
    fn terminal_preferences_are_backward_compatible_and_bounded() {
        let old: Settings = serde_json::from_str(r#"{"terminal":"ghostty"}"#).unwrap();
        assert_eq!(old.embedded, TerminalSettings::default());
        assert!(!old.embedded.copy_selection);
        assert!(old.embedded.confirm_close);
        let mut prefs = old.embedded;
        prefs.mode = ConnectionMode::External;
        prefs.cursor = TerminalCursor::Underline;
        prefs.font_size = Some(14);
        assert_eq!(
            serde_json::from_slice::<TerminalSettings>(&serde_json::to_vec(&prefs).unwrap())
                .unwrap(),
            prefs
        );
        assert!(prefs.valid());
        prefs.scrollback = 100_001;
        assert!(!prefs.valid());
        prefs.scrollback = 100;
        prefs.font_size = Some(5);
        assert!(!prefs.valid());
    }

    #[test]
    fn concurrent_edits_preserve_first_completed_write() {
        let dir = tempfile::tempdir().unwrap();
        let mut first = Store {
            dir: dir.path().into(),
            previous: None,
        };
        let mut stale = Store {
            dir: dir.path().into(),
            previous: None,
        };
        let mut index = Index::default();
        index.hidden.insert("staging".into());
        first.save(&index).unwrap();
        assert!(stale.save(&Index::default()).is_err());
        let bytes = Store::read(dir.path()).unwrap().unwrap();
        assert!(
            serde_json::from_slice::<Index>(&bytes)
                .unwrap()
                .hidden
                .contains("staging")
        );
        assert_eq!(
            fs::metadata(dir.path().join("hosts-v1.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
}
