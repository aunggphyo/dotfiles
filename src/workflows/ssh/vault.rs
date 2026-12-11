//! The JSON index is readable while locked. Each credential is authenticated
//! against its SSH destination and authentication method.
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
pub enum TerminalPreference {
    #[default]
    Auto,
    Ghostty,
    Alacritty,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub default_port: u16,
    pub default_username: String,
    pub auto_lock_seconds: u64,
    pub terminal: TerminalPreference,
    pub lock_on_connect: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_port: 22,
            default_username: String::new(),
            auto_lock_seconds: 300,
            terminal: TerminalPreference::Auto,
            lock_on_connect: true,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Sealed {
    nonce: [u8; 24],
    bytes: Vec<u8>,
}
#[derive(Clone, Serialize, Deserialize)]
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
}
impl Index {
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

// A timer drops the key even when Rofi is still waiting for input. Replacing
// the slot isolates a new unlock from the previous unlock's timer.
#[derive(Default)]
pub struct Session {
    key: Arc<Mutex<Option<Box<Key>>>>,
    timer: Option<std::sync::mpsc::Sender<()>>,
    pub deadline: Option<Instant>,
}
impl Session {
    pub fn unlocked(&self) -> bool {
        self.key.lock().unwrap().is_some()
    }
    pub fn lock(&mut self) {
        self.deadline = None;
        self.timer.take();
        self.key = Arc::default();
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
    pub fn refresh_timer(
        &mut self,
        lifetime: Option<Duration>,
        on_expire: Option<Box<dyn FnOnce() + Send>>,
    ) {
        let Some(existing) = self.key.lock().unwrap().clone() else {
            return;
        };
        self.cache(existing, lifetime, on_expire);
    }
    fn cache(
        &mut self,
        key: Box<Key>,
        lifetime: Option<Duration>,
        on_expire: Option<Box<dyn FnOnce() + Send>>,
    ) {
        self.timer.take();
        self.key = Arc::new(Mutex::new(Some(key)));
        let Some(lifetime) = lifetime else {
            self.deadline = None;
            return;
        };
        self.deadline = Some(Instant::now() + lifetime);
        let slot = Arc::downgrade(&self.key);
        let (stop, timer) = std::sync::mpsc::channel();
        self.timer = Some(stop);
        std::thread::spawn(move || {
            if matches!(
                timer.recv_timeout(lifetime),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ) && let Some(slot) = slot.upgrade()
            {
                slot.lock().unwrap().take();
                if let Some(cb) = on_expire {
                    cb();
                }
            }
        });
    }
    pub fn encrypt(&self, host: &Host, msg: &[u8]) -> Result<Sealed> {
        let slot = self.key.lock().unwrap();
        seal(slot.as_ref().ok_or("Vault has locked")?, &host.aad()?, msg)
    }
    pub fn decrypt(&self, host: &Host) -> Result<Secret> {
        let slot = self.key.lock().unwrap();
        open(
            slot.as_ref().ok_or("Vault has locked")?,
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
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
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
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        let mut bytes = vec![];
        std::io::Read::read_to_end(&mut file, &mut bytes)?;
        Ok(Some(bytes))
    }
    pub fn save(&mut self, index: &Index) -> Result<()> {
        let guard = File::open(&self.dir)?;
        guard.lock()?;
        if self.previous != Self::read(&self.dir)? {
            return fail("Another launcher changed the vault. Reopen the SSH menu.");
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
