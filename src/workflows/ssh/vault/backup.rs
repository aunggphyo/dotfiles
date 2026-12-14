//! Portable archives and one-shot import plans. Only destination ciphertext
//! survives the preview, even when the source is a plaintext password file.
use super::*;
use crate::workflows::ssh::{
    Auth,
    ui::{Backend, SecretText},
    valid_destination, valid_hostname, valid_username, visible,
};
use std::io::Read;

const LIMIT: u64 = 64 * 1024 * 1024;
const FORMAT: &str = "arch-ssh-backup";
const PARAMETERS: &str = "Argon2id-v19-m65536-t3-p1-32/XChaCha20-Poly1305";
const AAD: &[u8] = b"arch-ssh-backup/v1";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::workflows::ssh) struct Archive {
    format: String,
    version: u32,
    crypto: String,
    salt: [u8; 16],
    payload: Sealed,
}

fn validate_secret(host: &Host, secret: &[u8]) -> Result<()> {
    if secret.is_empty() {
        return fail("Empty credential");
    }
    if host.auth == Auth::Key {
        let key = secret
            .splitn(2, |b| *b == 0)
            .nth(1)
            .ok_or("Invalid identity")?;
        if key.len() > 1024 * 1024
            || !key.starts_with(b"-----BEGIN ")
            || !key.windows(12).any(|v| v == b"PRIVATE KEY-")
        {
            return fail("Invalid identity");
        }
    }
    Ok(())
}

pub(in crate::workflows::ssh) fn export(
    path: &Path,
    index: &Index,
    session: &Session,
) -> Result<()> {
    validate(index)?;
    for host in index.hosts.values().filter(|h| h.credential.is_some()) {
        validate_secret(host, &session.decrypt(host)?)?;
    }
    let salt = index.header.as_ref().ok_or("Missing vault")?.salt;
    let data = Zeroizing::new(serde_json::to_vec(index)?);
    let payload = {
        let slot = session.key.lock().unwrap();
        let key = Session::valid_key(&slot)?;
        open(key, CHECK, &index.header.as_ref().unwrap().check)?;
        seal(key, AAD, &data)?
    };
    let bytes = serde_json::to_vec(&Archive {
        format: FORMAT.into(),
        version: 1,
        crypto: PARAMETERS.into(),
        salt,
        payload,
    })?;
    if bytes.len() as u64 > LIMIT {
        return fail("Backup exceeds import limit");
    }
    let mut file = tempfile::NamedTempFile::new_in(path.parent().ok_or("Invalid path")?)?;
    file.write_all(&bytes)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path)?;
    Ok(())
}

pub(in crate::workflows::ssh) fn sample(path: &Path, password: SecretText) -> Result<()> {
    let mut index = Index::default();
    let mut session = Session::default();
    let pass = password.into_secret();
    session.unlock_with_password(&mut index, pass.clone(), Some(pass), None, None)?;
    let mut host = Host {
        alias: "demo".into(),
        hostname: "demo.example.com".into(),
        user: "demo".into(),
        port: Some(22),
        auth: Auth::Password,
        ..Default::default()
    };
    host.credential = Some(session.encrypt(&host, b"fictional-demo-only")?);
    index.hosts.insert("Demonstration host".into(), host);
    export(path, &index, &session)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::workflows::ssh) struct Plain {
    #[serde(default, rename = "header")]
    _header: Option<()>,
    #[serde(deserialize_with = "unique_hosts")]
    hosts: BTreeMap<String, PlainHost>,
    hidden: BTreeSet<String>,
    #[serde(default)]
    identities: BTreeSet<String>,
    #[serde(default, rename = "settings")]
    _settings: Option<Settings>,
}
fn unique_hosts<'de, D, T>(deserializer: D) -> std::result::Result<BTreeMap<String, T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Unique<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Unique<T> {
        type Value = BTreeMap<String, T>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("unique SSH hosts")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> std::result::Result<Self::Value, M::Error> {
            let mut hosts = BTreeMap::new();
            while let Some((name, host)) = map.next_entry()? {
                if hosts.insert(name, host).is_some() {
                    return Err(serde::de::Error::custom("Duplicate host name"));
                }
            }
            Ok(hosts)
        }
    }
    deserializer.deserialize_map(Unique(std::marker::PhantomData))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlainHost {
    alias: String,
    hostname: String,
    user: String,
    port: Option<u16>,
    auth: Auth,
    #[serde(default)]
    identity_file: String,
    #[serde(rename = "credential")]
    _credential: Option<()>,
    password: Option<SecretText>,
}
pub(in crate::workflows::ssh) enum Source {
    Encrypted(Archive),
    Legacy(Index),
    Json(Plain),
    Config(Secret),
}

pub(in crate::workflows::ssh) fn read(path: &Path, mode: u32) -> Result<Source> {
    let file = File::options()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return fail("Choose a regular file");
    }
    let mut bytes = Secret::default();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return fail("File too large");
    }
    let text = std::str::from_utf8(&bytes)?.trim_start();
    let source = if text.starts_with('{') {
        #[derive(Deserialize)]
        struct Signature {
            #[serde(default)]
            header: Option<serde::de::IgnoredAny>,
            #[serde(default)]
            format: Option<String>,
            version: Option<u32>,
        }
        let sig: Signature = serde_json::from_slice(&bytes)?;
        if sig.format.is_some() || sig.version.is_some() {
            let a: Archive = serde_json::from_slice(&bytes)?;
            if a.format != FORMAT || a.version != 1 || a.crypto != PARAMETERS {
                return fail("Unsupported archive");
            }
            Source::Encrypted(a)
        } else if sig.header.is_some() {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Legacy {
                header: Header,
                #[serde(deserialize_with = "unique_hosts")]
                hosts: BTreeMap<String, Host>,
                hidden: BTreeSet<String>,
                #[serde(default)]
                settings: Settings,
                #[serde(default)]
                identities: BTreeSet<String>,
            }
            let old: Legacy = serde_json::from_slice(&bytes)?;
            Source::Legacy(Index {
                header: Some(old.header),
                hosts: old.hosts,
                hidden: old.hidden,
                settings: old.settings,
                identities: old.identities,
            })
        } else {
            Source::Json(serde_json::from_slice(&bytes)?)
        }
    } else if text.contains(['{', '}']) || text.contains("PRIVATE KEY") || text.starts_with('[') {
        return fail("Unknown format");
    } else {
        Source::Config(bytes)
    };
    if (mode == 1 && source.encrypted()) || (mode == 2 && !source.encrypted()) {
        return fail("Wrong import mode");
    }
    Ok(source)
}

fn valid_host(name: &str, h: &Host) -> bool {
    !name.trim().is_empty()
        && !name.chars().any(char::is_control)
        && valid_destination(&h.alias)
        && valid_hostname(&h.hostname)
        && (h.user.is_empty() || valid_username(&h.user))
        && h.port != Some(0)
        && !h.identity_file.chars().any(char::is_control)
        && (h.credential.is_none() || h.identity_file.is_empty())
        && (h.auth != Auth::Password || (!h.user.is_empty() && h.credential.is_some()))
}
fn validate(index: &Index) -> Result<()> {
    let s = &index.settings;
    if s.default_port == 0
        || s.auto_lock_seconds > 86400
        || !s.embedded.valid()
        || (!s.default_username.is_empty() && !valid_username(&s.default_username))
        || index
            .identities
            .iter()
            .any(|p| p.is_empty() || p.chars().any(char::is_control))
        || index.hosts.iter().any(|(n, h)| !valid_host(n, h))
    {
        return fail("Invalid SSH data");
    }
    Ok(())
}

pub(in crate::workflows::ssh) struct Plan {
    base: Vec<u8>,
    incoming: Index,
    existing: BTreeMap<String, Host>,
    pub summary: String,
    pub encrypted: bool,
}
impl Source {
    pub fn encrypted(&self) -> bool {
        matches!(self, Self::Encrypted(_) | Self::Legacy(_))
    }
    pub fn prepare(self, b: &Backend, password: SecretText) -> Result<Plan> {
        let encrypted = self.encrypted();
        let mut invalid = 0;
        let mut sensitive = false;
        let (mut incoming, format, source) = match self {
            Self::Encrypted(a) => {
                let key = derive(&password.into_secret(), &a.salt)?;
                let raw = open(&key, AAD, &a.payload)?;
                let index: Index = serde_json::from_slice(&raw)?;
                let header = index.header.as_ref().ok_or("Missing header")?;
                if header.salt != a.salt {
                    return fail("Bad salt");
                }
                open(&key, CHECK, &header.check)?;
                let mut session = Session::default();
                session.cache(key, None, None);
                (index, "Encrypted backup v1", Some(session))
            }
            Self::Legacy(mut index) => {
                let mut session = Session::default();
                session.unlock_with_password(
                    &mut index,
                    password.into_secret(),
                    None,
                    None,
                    None,
                )?;
                (index, "Legacy vault v1 · readable metadata", Some(session))
            }
            Self::Json(p) => {
                let Plain {
                    hosts,
                    hidden,
                    identities,
                    ..
                } = p;
                let mut index = Index {
                    hidden,
                    identities,
                    ..Default::default()
                };
                for (name, h) in hosts {
                    let mut host = Host {
                        alias: h.alias,
                        hostname: h.hostname,
                        user: h.user,
                        auth: h.auth,
                        port: h.port,
                        identity_file: h.identity_file,
                        credential: None,
                    };
                    if let Some(pass) = h.password {
                        sensitive = true;
                        let pass = pass.into_secret();
                        if pass.is_empty() || host.auth != Auth::Password {
                            return fail("Invalid password field");
                        }
                        host.credential = Some(b.session.encrypt(&host, &pass)?);
                    }
                    if valid_host(&name, &host) {
                        index.hosts.insert(name, host);
                    } else {
                        invalid += 1;
                    }
                }
                (index, "Plain JSON · unversioned", None)
            }
            Self::Config(bytes) => {
                let index = parse_config(std::str::from_utf8(&bytes)?, &mut invalid)?;
                (index, "OpenSSH · unversioned", None)
            }
        };
        validate(&incoming)?;
        if !encrypted && incoming.hosts.is_empty() && incoming.identities.is_empty() {
            return fail("No valid entries");
        }
        if let Some(source) = source {
            for host in incoming
                .hosts
                .values_mut()
                .filter(|h| h.credential.is_some())
            {
                let secret = source.decrypt(host)?;
                validate_secret(host, &secret)?;
                host.credential = Some(b.session.encrypt(host, &secret)?);
            }
        }
        incoming.header = None;
        let dest = b.index()?;
        let existing = visible(dest)?;
        let duplicates = incoming
            .hosts
            .keys()
            .filter(|k| existing.contains_key(*k) || dest.hidden.contains(*k))
            .count();
        let refs = incoming.identities.intersection(&dest.identities).count();
        let keys = incoming
            .hosts
            .values()
            .filter(|h| h.auth == Auth::Key && h.credential.is_some())
            .count();
        let paths = incoming
            .hosts
            .values()
            .filter(|h| !h.identity_file.is_empty())
            .map(|h| &h.identity_file)
            .chain(incoming.identities.iter())
            .collect::<BTreeSet<_>>()
            .len();
        let mut summary = format!(
            "{format}\nHosts: {} valid · {invalid} invalid or unsupported\nIdentities: {keys} managed keys · {paths} file references\nDuplicates: {duplicates} hosts · {refs} registered paths",
            incoming.hosts.len()
        );
        if sensitive {
            summary.push_str("\nPlaintext passwords detected. Secure the source file.\nImported passwords will be encrypted.")
        }
        if encrypted {
            summary.push_str("\nPreferences and hidden aliases are optional.")
        }
        Ok(Plan {
            base: serde_json::to_vec(dest)?,
            incoming,
            existing,
            summary,
            encrypted,
        })
    }
}

fn parse_config(text: &str, invalid: &mut usize) -> Result<Index> {
    let mut index = Index::default();
    use crate::workflows::ssh::{ConfigWatch, configured_text};
    let mut watch = ConfigWatch {
        import_invalid: Some(0),
        ..Default::default()
    };
    configured_text(
        text,
        &crate::common::home()?,
        &mut index.hosts,
        &mut vec![],
        &mut vec![],
        &mut watch,
    );
    *invalid += watch.import_invalid.unwrap_or_default();
    index.hosts.retain(|n, h| {
        if h.hostname.is_empty() {
            h.hostname = h.alias.clone()
        }
        let valid = valid_host(n, h);
        if !valid {
            *invalid += 1
        }
        valid
    });
    Ok(index)
}

#[derive(Clone, Copy, PartialEq)]
pub(in crate::workflows::ssh) enum Policy {
    Skip,
    Merge,
    Replace,
}
impl Plan {
    pub fn apply(self, b: &mut Backend, policy: Policy, preferences: bool) -> Result<usize> {
        let mut next = b.index()?.clone();
        if serde_json::to_vec(&next)? != self.base
            || serde_json::to_vec(&visible(&next)?)? != serde_json::to_vec(&self.existing)?
        {
            return fail("Destination changed");
        }
        let mut count = 0;
        for (name, host) in self.incoming.hosts {
            if next.hidden.contains(&name) && policy != Policy::Replace {
                continue;
            }
            if let Some(old) = self.existing.get(&name) {
                match policy {
                    Policy::Skip => continue,
                    Policy::Merge => {
                        // Never redirect a stored credential or overwrite an identity.
                        if host.credential.is_some()
                            || old.credential.is_some()
                            || old.alias != host.alias
                            || old.hostname != host.hostname
                            || old.auth != host.auth
                            || (!old.user.is_empty() && old.user != host.user)
                            || (old.port.is_some() && old.port != host.port)
                            || (!old.identity_file.is_empty()
                                && old.identity_file != host.identity_file)
                        {
                            continue;
                        }
                        if old.user == host.user
                            && old.port == host.port
                            && old.identity_file == host.identity_file
                            && host.credential.is_none()
                        {
                            continue;
                        }
                    }
                    Policy::Replace => {}
                }
            }
            next.hidden.remove(&name);
            next.hosts.insert(name, host);
            count += 1;
        }
        next.identities.extend(self.incoming.identities);
        if preferences && self.encrypted {
            next.settings = self.incoming.settings;
            next.hidden.extend(
                self.incoming
                    .hidden
                    .into_iter()
                    .filter(|n| !next.hosts.contains_key(n)),
            );
        }
        if serde_json::to_vec(&next)? != self.base {
            b.commit(next)?;
        }
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflows::ssh::ui::Request;
    #[test]
    #[ignore = "requires an empty isolated ARCH_SSH_GUI_FIXTURE home"]
    fn archive_round_trip() {
        let root = PathBuf::from(std::env::var_os("ARCH_SSH_GUI_FIXTURE").unwrap());
        assert_eq!(crate::common::home().unwrap(), root);
        let disk = Store::load().unwrap().0.file_path();
        assert_eq!(disk, root.join(".local/share/arch-ssh/hosts-v1.json"));
        assert!(!disk.exists());
        let mut b = Backend::new(Arc::new(|| {})).unwrap();
        let dest = || SecretText::new("destination");
        b.manage(Request::Unlock {
            master: dest(),
            confirm: Some(dest()),
        })
        .unwrap();
        let mut src = Index::default();
        let mut session = Session::default();
        let pass = || SecretText::new("original");
        session
            .unlock_with_password(
                &mut src,
                pass().into_secret(),
                Some(pass().into_secret()),
                None,
                None,
            )
            .unwrap();
        let pair = tempfile::tempdir_in(&root).unwrap();
        let path = pair.path().join("test-ed25519");
        assert!(
            std::process::Command::new("ssh-keygen")
                .args(["-q", "-t", "ed25519", "-N", "demo-passphrase", "-f"])
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        let key = crate::workflows::ssh::read_private_key(
            path.to_str().unwrap(),
            Zeroizing::new(b"demo-passphrase".to_vec()),
        )
        .unwrap();
        drop(pair);
        for (name, auth, value) in [
            ("secret", Auth::Password, b"fictional-password".as_slice()),
            ("identity", Auth::Key, key.as_slice()),
        ] {
            let mut host = Host {
                alias: name.into(),
                hostname: "test.example.com".into(),
                user: "developer".into(),
                port: Some(2222),
                auth,
                ..Default::default()
            };
            host.credential = Some(session.encrypt(&host, value).unwrap());
            src.hosts.insert(name.into(), host);
        }
        src.settings.default_port = 2022;
        src.identities.insert("/example/path".into());
        src.hidden.insert("hidden".into());
        let file = root.join("backup.conf");
        export(&file, &src, &session).unwrap();
        assert!(export(&file, &src, &session).is_err());
        let data = fs::read_to_string(&file).unwrap();
        for word in [
            "fictional-password",
            "PRIVATE KEY",
            "demo-passphrase",
            "test.example.com",
            "developer",
        ] {
            assert!(!data.contains(word));
        }
        let before = fs::read(&disk).unwrap();
        assert!(read(&file, 1).is_err());
        assert!(read(&file, 0).unwrap().prepare(&b, dest()).is_err());
        let mut archive: Archive = serde_json::from_str(&data).unwrap();
        archive.payload.bytes[0] ^= 1;
        let broken = root.join("bad.json");
        fs::write(&broken, serde_json::to_vec(&archive).unwrap()).unwrap();
        assert!(read(&broken, 0).unwrap().prepare(&b, pass()).is_err());
        archive.version = 42;
        fs::write(&broken, serde_json::to_vec(&archive).unwrap()).unwrap();
        assert!(read(&broken, 0).is_err());
        assert_eq!(before, fs::read(&disk).unwrap());
        let plan = read(&file, 0).unwrap().prepare(&b, pass()).unwrap();
        assert_eq!(plan.apply(&mut b, Policy::Skip, true).unwrap(), 2);
        b.manage(Request::Lock).unwrap();
        b.manage(Request::Unlock {
            master: dest(),
            confirm: None,
        })
        .unwrap();
        let index = b.index().unwrap();
        assert_eq!(index.settings, src.settings);
        assert_eq!(index.identities, src.identities);
        assert_eq!(index.hidden, src.hidden);
        for (n, h) in &src.hosts {
            let restored = &index.hosts[n];
            assert_eq!(h.aad().unwrap(), restored.aad().unwrap());
            assert!(h.credential != restored.credential);
            assert_eq!(
                b.session.decrypt(restored).unwrap().as_slice(),
                session.decrypt(h).unwrap().as_slice()
            );
        }
        let old = root.join("old.json");
        fs::write(&old, serde_json::to_vec(&src).unwrap()).unwrap();
        let plan = read(&old, 2).unwrap().prepare(&b, pass()).unwrap();
        assert_eq!(plan.apply(&mut b, Policy::Skip, false).unwrap(), 0);
        let plan = read(&old, 2).unwrap().prepare(&b, pass()).unwrap();
        assert_eq!(plan.apply(&mut b, Policy::Replace, false).unwrap(), 2);
        let demo = root.join("sample");
        sample(&demo, pass()).unwrap();
        let plan = read(&demo, 0).unwrap().prepare(&b, pass()).unwrap();
        assert_eq!(plan.apply(&mut b, Policy::Skip, false).unwrap(), 1);
        let plain = root.join("plain");
        fs::write(&plain,r#"{"hosts":{"plain":{"alias":"plain","hostname":"plain.example.com","user":"alice","auth":"password","password":"plaintext-demo"}},"hidden":[]}"#).unwrap();
        assert!(read(&plain, 2).is_err());
        let plan = read(&plain, 0).unwrap().prepare(&b, dest()).unwrap();
        assert!(plan.summary.contains("Plaintext"));
        plan.apply(&mut b, Policy::Skip, false).unwrap();
        assert!(
            !fs::read_to_string(&disk)
                .unwrap()
                .contains("plaintext-demo")
        );
        assert_eq!(
            b.session
                .decrypt(&b.index().unwrap().hosts["plain"])
                .unwrap()
                .as_slice(),
            b"plaintext-demo"
        );
        fs::write(&plain, "Host abc\nHost bad\n Port 0").unwrap();
        let plan = read(&plain, 0).unwrap().prepare(&b, dest()).unwrap();
        assert!(plan.summary.contains("1 invalid"));
        plan.apply(&mut b, Policy::Skip, false).unwrap();
        fs::write(&plain, "Host abc\n User demo\n Port 23").unwrap();
        let plan = || read(&plain, 1).unwrap();
        let stale = plan().prepare(&b, dest()).unwrap();
        assert_eq!(
            plan()
                .prepare(&b, dest())
                .unwrap()
                .apply(&mut b, Policy::Merge, false)
                .unwrap(),
            1
        );
        assert_eq!(b.index().unwrap().hosts["abc"].port, Some(23));
        let before = fs::read(&disk).unwrap();
        assert!(stale.apply(&mut b, Policy::Replace, false).is_err());
        assert_eq!(before, fs::read(&disk).unwrap());
    }
}
