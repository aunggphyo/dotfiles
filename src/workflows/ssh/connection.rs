//! OpenSSH owns the terminal and the SSH protocol. One-shot local sockets
//! deliver passwords only to the direct OpenSSH askpass child.
use super::super::session::{TERMINALS, launch_terminal};
use super::{Auth, ChildGuard, Host, Result, Secret, exists, fail, harden, runtime};
use rustix::net::sockopt::socket_peercred;
use std::{
    env, fmt, fs,
    io::{Read, Write},
    os::fd::AsFd,
    os::unix::{
        fs::{MetadataExt, PermissionsExt, symlink},
        net::{UnixListener, UnixStream},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

#[derive(Debug)]
pub(super) struct NeedPassphrase;
impl fmt::Display for NeedPassphrase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Enter private key passphrase")
    }
}
impl std::error::Error for NeedPassphrase {}

struct Channel {
    dir: tempfile::TempDir,
    listener: UnixListener,
}
impl Channel {
    fn new() -> Result<Self> {
        let base = runtime()?;
        fs::create_dir_all(&base)?;
        let dir = tempfile::Builder::new()
            .prefix("ssh-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(base)?;
        let path = dir.path().join("socket");
        let listener = UnixListener::bind(&path)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        Ok(Self { dir, listener })
    }
    fn accept(&self, parent: Option<u32>) -> Result<Option<UnixStream>> {
        let stream = match self.listener.accept() {
            Ok((s, _)) => s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let peer = socket_peercred(&stream)?;
        if peer.uid != rustix::process::getuid() {
            return Ok(None);
        }
        let proc = PathBuf::from(format!("/proc/{}", peer.pid.as_raw_nonzero()));
        let ours = fs::metadata("/proc/self/exe")?;
        if !fs::metadata(proc.join("exe"))
            .is_ok_and(|m| m.dev() == ours.dev() && m.ino() == ours.ino())
        {
            return Ok(None);
        }
        if let Some(parent) = parent {
            let status = fs::read_to_string(proc.join("status"))?;
            if !status
                .lines()
                .find_map(|s| s.strip_prefix("PPid:"))
                .is_some_and(|s| s.trim() == parent.to_string())
            {
                return Ok(None);
            }
        }
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        Ok(Some(stream))
    }
}
fn args(host: &Host, managed: bool) -> Result<Vec<String>> {
    if host.alias.starts_with('-') || host.alias.is_empty() {
        return fail("Invalid SSH alias");
    }
    let mut args = vec!["-oStrictHostKeyChecking=yes".into()];
    if managed {
        if !super::valid_destination(&host.hostname)
            || !host.user.is_empty() && !super::valid_destination(&host.user)
        {
            return fail("Invalid SSH destination");
        }
        args.push(format!("-oHostName={}", host.hostname));
        if !host.user.is_empty() {
            args.extend(["-l".into(), host.user.clone()]);
        }
        if let Some(port) = host.port {
            args.extend(["-p".into(), port.to_string()]);
        }
        args.push(
            match host.auth {
                Auth::Password => "-oPreferredAuthentications=password",
                Auth::Key => "-oPreferredAuthentications=publickey",
            }
            .into(),
        );
    }
    if host.credential.is_some() {
        args.extend(
            [
                "-oControlPath=none",
                "-oForwardAgent=no",
                "-oNumberOfPasswordPrompts=1",
                "-oBatchMode=no",
            ]
            .map(String::from),
        );
        match host.auth {
            Auth::Key => args.extend(
                [
                    "-oIdentityFile=none",
                    "-oIdentitiesOnly=no",
                    "-oPubkeyAuthentication=yes",
                ]
                .map(String::from),
            ),
            Auth::Password => args.push("-oPasswordAuthentication=yes".into()),
        }
    }
    args.extend(["--".into(), host.alias.clone()]);
    Ok(args)
}

pub(super) fn available_terminals() -> Vec<(&'static str, &'static str)> {
    TERMINALS
        .iter()
        .copied()
        .filter(|(program, _)| exists(program))
        .collect()
}

pub(super) fn preferred_terminal<'a>(pref: &str, available: &[(&'a str, &str)]) -> Option<&'a str> {
    available
        .iter()
        .map(|t| t.0)
        .find(|&program| program == pref)
}

fn select_terminal(pref: &str) -> Result<&'static str> {
    let available = available_terminals();
    preferred_terminal(pref, &available)
        .or_else(|| available.first().map(|t| t.0))
        .ok_or_else(|| "No supported terminal emulator found in PATH for SSH".into())
}

const SSH_TERM: &str = "xterm-256color";

fn launch_ssh(terminal: &str, args: &[String]) -> Result<()> {
    // The emulator sets TERM for its child, so apply the override inside it.
    let term = format!("TERM={SSH_TERM}");
    let mut cmd = vec!["env", &term, "ssh"];
    cmd.extend(args.iter().map(String::as_str));
    launch_terminal(terminal, &[], &cmd)
}

pub(super) fn connect(
    host: &Host,
    managed: bool,
    secret: Option<Secret>,
    terminal_pref: &str,
    passphrase: Option<Secret>,
    on_launched: Option<Box<dyn FnOnce() + Send>>,
) -> Result<()> {
    let terminal = select_terminal(terminal_pref)?;
    let ssh = args(host, managed)?;
    let Some(secret) = secret else {
        launch_ssh(terminal, &ssh)?;
        if let Some(cb) = on_launched {
            cb();
        }
        return Ok(());
    };
    let channel = Channel::new()?;
    if host.auth == Auth::Key {
        return key_connection(terminal, ssh, secret, passphrase, &channel, on_launched);
    }
    let helper = channel.dir.path().join("arch-ssh-askpass");
    symlink(env::current_exe()?, &helper)?;
    let exe = env::current_exe()?;
    let socket = channel.dir.path().join("socket");
    launch_terminal(
        terminal,
        &[],
        &[
            exe.to_str().ok_or("Invalid executable path")?,
            "__ssh-session",
            socket.to_str().ok_or("Invalid socket path")?,
        ],
    )?;
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut parent = None;
    let mut process = None;
    while Instant::now() < deadline {
        if let Some(fd) = &process {
            use rustix::event::{PollFd, PollFlags, Timespec, poll};
            if poll(
                &mut [PollFd::new(fd, PollFlags::IN)],
                Some(&Timespec::default()),
            )? != 0
            {
                return fail("SSH exited before requesting the password");
            }
        }
        if let Some(mut stream) = channel.accept(parent)? {
            if parent.is_some() {
                stream.write_all(&secret)?;
                if let Some(cb) = on_launched {
                    cb();
                }
                return Ok(());
            }
            // The terminal only receives the public arguments. Its exec into
            // ssh retains this PID for authenticating the subsequent askpass.
            let pid = socket_peercred(&stream)?.pid;
            let cmdline = fs::read(format!("/proc/{}/cmdline", pid.as_raw_nonzero()))?;
            if cmdline.split(|b| *b == 0).nth(1) != Some(b"__ssh-session") {
                continue;
            }
            serde_json::to_writer(&mut stream, &ssh)?;
            parent = Some(pid.as_raw_nonzero().get() as u32);
            process = Some(rustix::process::pidfd_open(
                pid,
                rustix::process::PidfdFlags::empty(),
            )?);
        }
        thread::sleep(Duration::from_millis(25));
    }
    fail("SSH password request timed out")
}

fn key_connection(
    terminal: &str,
    mut args: Vec<String>,
    secret: Secret,
    passphrase: Option<Secret>,
    channel: &Channel,
    on_launched: Option<Box<dyn FnOnce() + Send>>,
) -> Result<()> {
    let agent = channel.dir.path().join("agent");
    // Command mode ties the private agent to a bounded lifetime, including
    // when the launcher or terminal is terminated during authentication.
    let mut guard = ChildGuard(Some(
        Command::new("ssh-agent")
            .arg("-a")
            .arg(&agent)
            .args(["-t", "120", "sleep", "125"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?,
    ));
    let lease = guard.0.as_mut().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !agent.exists() {
        if lease.try_wait()?.is_some() || Instant::now() >= deadline {
            return fail("Private SSH agent did not start");
        }
        thread::sleep(Duration::from_millis(20));
    }
    let split = secret
        .iter()
        .position(|b| *b == 0)
        .ok_or("Invalid private key record")?;
    let (pass, data) = secret.split_at(split);
    let effective_pass = if pass.is_empty() {
        passphrase.as_deref().map_or(&[][..], |v| v.as_slice())
    } else {
        pass
    };
    let mut add = Command::new("ssh-add");
    add.args(["-q", "-t", "120", "-"])
        .env("SSH_AUTH_SOCK", &agent);
    load_identity(add, effective_pass, &data[1..])?;
    drop(secret);
    drop(passphrase);
    args.insert(0, format!("-oIdentityAgent={}", agent.display()));
    launch_ssh(terminal, &args)?;
    if let Some(cb) = on_launched {
        cb();
    }
    lease.wait()?;
    Ok(())
}

// The askpass executable is a symlink to this binary inside a private
// directory. Its environment contains only the path. ssh/ssh-add receive
// the response through their native askpass pipe.
pub(crate) fn askpass(path: &Path, prompt: &str) -> Result<()> {
    harden()?;
    if env::var_os("SSH_ASKPASS_PROMPT").is_some()
        || !(prompt.ends_with("password: ")
            || prompt.ends_with("password:")
            || prompt.starts_with("Enter passphrase for "))
    {
        return fail("Unexpected SSH prompt");
    }
    let mut stream = UnixStream::connect(
        path.parent()
            .ok_or("Missing askpass directory")?
            .join("socket"),
    )?;
    let mut data = Secret::new(Vec::with_capacity(8193));
    Read::by_ref(&mut stream)
        .take(8193)
        .read_to_end(&mut data)?;
    if data.is_empty() || data.len() > 8192 {
        return fail("SSH credential unavailable");
    }
    rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable)?;
    let mut out = fs::File::from(std::io::stdout().as_fd().try_clone_to_owned()?);
    out.write_all(&data)?;
    out.write_all(b"\n")?;
    Ok(())
}

fn load_identity(mut command: Command, secret: &[u8], key: &[u8]) -> Result<()> {
    let channel = Channel::new()?;
    let helper = channel.dir.path().join("arch-ssh-askpass");
    symlink(env::current_exe()?, &helper)?;
    command
        .env("SSH_ASKPASS", &helper)
        .env("SSH_ASKPASS_REQUIRE", "force")
        .env("LC_ALL", "C");
    let mut guard = ChildGuard(Some(
        command
            .stdin(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?,
    ));
    let child = guard.0.as_mut().unwrap();
    child.stdin.take().unwrap().write_all(key)?;
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        if let Some(mut stream) = channel.accept(Some(child.id()))? {
            if secret.is_empty() {
                return Err(NeedPassphrase.into());
            }
            stream.write_all(secret)?;
            break;
        }
        if child.try_wait()?.is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    drop(channel);
    if !child.wait()?.success() {
        return fail("OpenSSH could not load the private key");
    }
    Ok(())
}

pub(crate) fn session(argv: &[String]) -> Result<()> {
    harden()?;
    let [socket] = argv else {
        return fail("Invalid SSH terminal request");
    };
    let path = Path::new(socket);
    let stream = UnixStream::connect(path)?;
    let args: Vec<String> = serde_json::from_reader(stream)?;
    let helper = path
        .parent()
        .ok_or("Invalid askpass path")?
        .join("arch-ssh-askpass");
    Err(Command::new("/usr/bin/ssh")
        .args(args)
        .env("TERM", SSH_TERM)
        .env("SSH_ASKPASS", helper)
        .env("SSH_ASKPASS_REQUIRE", "force")
        .env("LC_ALL", "C")
        .exec()
        .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_args_enforce_strict_host_key_checking_and_managed_fields() {
        let host = Host {
            alias: "prod".into(),
            hostname: "10.0.0.2".into(),
            user: "deploy".into(),
            port: Some(2222),
            auth: Auth::Password,
            credential: None,
        };
        let unmanaged = args(&host, false).unwrap();
        assert_eq!(unmanaged, ["-oStrictHostKeyChecking=yes", "--", "prod"]);

        let managed = args(&host, true).unwrap();
        assert_eq!(
            managed,
            [
                "-oStrictHostKeyChecking=yes",
                "-oHostName=10.0.0.2",
                "-l",
                "deploy",
                "-p",
                "2222",
                "-oPreferredAuthentications=password",
                "--",
                "prod",
            ]
        );

        let bad = Host {
            alias: "-oProxyCommand=id".into(),
            ..host
        };
        assert!(args(&bad, true).is_err());
    }
}
