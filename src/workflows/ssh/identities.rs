use super::{Result, Secret, fail, home};
use std::{
    fs,
    io::Write,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub(super) struct Identity {
    pub path: String,
    pub kind: String,
    pub fingerprint: String,
    pub public: Option<String>,
    pub exists: bool,
}

pub(super) fn inspect(path: String) -> Identity {
    let public = public_key(&path);
    let (mut kind, mut fingerprint) = ("Unknown type".into(), "Fingerprint unavailable".into());
    if public.is_some() {
        let sidecar = format!("{path}.pub");
        if let Ok(output) = Command::new("ssh-keygen").args(["-lf", &sidecar]).output()
            && output.status.success()
        {
            let line = String::from_utf8_lossy(&output.stdout);
            if let Some(value) = line.split_whitespace().nth(1) {
                fingerprint = value.into();
            }
            if let Some((_, value)) = line.trim_end().rsplit_once(" (") {
                kind = value.trim_end_matches(')').into();
            }
        }
    }
    Identity {
        exists: Path::new(&path).is_file(),
        path,
        kind,
        fingerprint,
        public,
    }
}

fn public_key(path: &str) -> Option<String> {
    let path = format!("{path}.pub");
    use std::io::Read;
    let file = fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut value = String::new();
    file.take(64 * 1024).read_to_string(&mut value).ok()?;
    // Copy only the public key fields. A sidecar can contain arbitrary comments.
    let mut words = value.split_whitespace();
    let kind = words.next()?;
    let body = words.next()?;
    if !kind.starts_with("ssh-") && !kind.starts_with("ecdsa-") && !kind.starts_with("sk-") {
        return None;
    }
    if !body
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b))
    {
        return None;
    }
    Some(format!("{kind} {body}"))
}

pub(super) fn generate(name: &str, passphrase: Secret) -> Result<(tempfile::TempDir, PathBuf)> {
    if !super::valid_destination(name) || name.contains([':', '%']) {
        return fail("Use letters, numbers, periods, underscores or hyphens for the key name");
    }
    if passphrase.len() < 5 || passphrase.contains(&b'\n') || passphrase.contains(&0) {
        return fail("Use a passphrase of at least five characters");
    }
    let ssh = home()?.join(".ssh");
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&ssh)?;
    let dir = tempfile::Builder::new()
        .prefix("arch-key-")
        .tempdir_in(ssh)?;
    let path = dir.path().join(name);
    let mut command = Command::new("ssh-keygen");
    command
        .args(["-q", "-t", "ed25519", "-f"])
        .arg(&path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .env("SSH_ASKPASS_REQUIRE", "never");
    // Without a controlling terminal ssh-keygen reads its two prompts from stdin.
    unsafe {
        command.pre_exec(|| rustix::process::setsid().map(|_| ()).map_err(Into::into));
    }
    let mut child = command.spawn()?;
    let result = (|| -> std::io::Result<()> {
        let mut input = child.stdin.take().expect("piped key generation");
        input.write_all(&passphrase)?;
        input.write_all(b"\n")?;
        input.write_all(&passphrase)?;
        input.write_all(b"\n")
    })();
    drop(passphrase);
    let status = child.wait()?;
    result?;
    if !status.success() {
        return fail("Could not generate the SSH key");
    }
    Ok((dir, path))
}
