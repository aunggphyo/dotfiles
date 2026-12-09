use crate::common::{Result, fail};
use serde::{Deserialize, Serialize};
use std::{
    env,
    fs::{self, File},
    io::{BufRead, BufReader, Write},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

const SESSION: &str = "/run/outline-vpn";
const READY: &str = "/run/outline-vpn.ready";
const HELPER: &str = "/usr/local/lib/outline-vpn/outline-vpn";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum State {
    Disconnected,
    Connecting,
    Connected,
    Disconnecting,
    Error(String),
}

impl State {
    pub fn label(&self) -> &str {
        match self {
            Self::Disconnected => "Disconnected",
            Self::Connecting => "Connecting",
            Self::Connected => "Connected",
            Self::Disconnecting => "Disconnecting",
            Self::Error(message) => message,
        }
    }
}

pub fn runtime() -> Result<PathBuf> {
    let uid = unsafe { libc::geteuid() };
    if uid == 0 {
        return fail("Run the Outline desktop control as your desktop user.");
    }
    let dir = PathBuf::from(format!("/run/user/{uid}/dotfiles-outline"));
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&dir)?;
    Ok(dir)
}

fn file(name: &str) -> Result<File> {
    Ok(File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(runtime()?.join(name))?)
}

fn gate() -> Result<File> {
    let f = file("dispatch.lock")?;
    f.lock()?;
    Ok(f)
}

fn store(state: &State) -> Result<()> {
    let dir = runtime()?;
    let mut staged = tempfile::NamedTempFile::new_in(&dir)?;
    serde_json::to_writer(&mut staged, state)?;
    staged.persist(dir.join("state"))?;
    Ok(())
}

fn saved() -> State {
    runtime()
        .ok()
        .and_then(|dir| fs::read(dir.join("state")).ok())
        .and_then(|s| serde_json::from_slice(&s).ok())
        .unwrap_or(State::Disconnected)
}

// Read the root-published identity only after the helper's end-to-end probe.
// Check the same live daemon and attached kernel interface on every refresh.
pub fn ready_since() -> Option<std::time::SystemTime> {
    fs::metadata(READY).ok()?.modified().ok()
}

fn verified() -> bool {
    let Ok(marker) = fs::read_to_string(READY) else {
        return false;
    };
    let ids: Vec<_> = marker.split_whitespace().collect();
    let [pid, start, index] = ids.as_slice() else {
        return false;
    };
    if pid.parse::<u32>().is_err() {
        return false;
    }
    let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    stat.rsplit_once(')')
        .and_then(|(_, tail)| tail.split_whitespace().nth(19))
        == Some(*start)
        && fs::read_to_string("/sys/class/net/tun0/ifindex").is_ok_and(|s| s.trim() == *index)
        && fs::read_to_string("/sys/class/net/tun0/carrier").is_ok_and(|s| s.trim() == "1")
        && Path::new("/sys/class/net/tun0/tun_flags").exists()
}

fn busy(f: &File) -> Result<bool> {
    match f.try_lock() {
        Ok(()) => Ok(false),
        Err(std::fs::TryLockError::WouldBlock) => Ok(true),
        Err(std::fs::TryLockError::Error(e)) => Err(e.into()),
    }
}

fn observed() -> State {
    if verified() {
        State::Connected
    } else if Path::new(SESSION).exists() {
        State::Error("Incomplete Outline session. Click to run recovery.".into())
    } else {
        State::Disconnected
    }
}

pub fn status() -> Result<State> {
    let _gate = gate()?;
    if busy(&file("operation.lock")?)? {
        return Ok(saved());
    }
    let actual = observed();
    Ok(match saved() {
        State::Error(e) => State::Error(e),
        _ => actual,
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Connect,
    Cancel,
    Disconnect,
    Toggle,
}

pub fn connect() -> Result<()> {
    dispatch(Action::Connect)
}
pub fn cancel() -> Result<()> {
    dispatch(Action::Cancel)
}
pub fn disconnect() -> Result<()> {
    dispatch(Action::Disconnect)
}
pub fn toggle() -> Result<()> {
    dispatch(Action::Toggle)
}

fn dispatch(action: Action) -> Result<()> {
    let _gate = gate()?;
    let lock = file("operation.lock")?;
    if busy(&lock)? {
        if matches!(action, Action::Toggle | Action::Cancel | Action::Disconnect)
            && saved() == State::Connecting
        {
            store(&State::Disconnecting)?;
        }
        return Ok(());
    }
    let down = match action {
        Action::Cancel => return Ok(()),
        Action::Connect if observed() != State::Disconnected => {
            return fail("Outline already active or needs recovery.");
        }
        Action::Connect => false,
        Action::Disconnect => true,
        Action::Toggle => Path::new(SESSION).exists() || verified(),
    };
    if !Path::new(HELPER).is_file() {
        let message = format!("Missing root-installed {HELPER}");
        store(&State::Error(message.clone()))?;
        return fail(message);
    }
    store(if down {
        &State::Disconnecting
    } else {
        &State::Connecting
    })?;
    // The child inherits the locked open file description on stdin. There
    // is no unlocked hand-off window, even across a Waybar reload.
    if let Err(e) = Command::new(env::current_exe()?)
        .args(["--outline", "worker", if down { "down" } else { "up" }])
        .stdin(lock)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
    {
        store(&State::Error("Could not start the Outline worker.".into()))?;
        return Err(e.into());
    }
    Ok(())
}

fn diagnostic(line: &str) -> Option<&'static str> {
    [
        (
            "HTTPS probe",
            "Tunnel HTTPS check failed. Check the server and uplink.",
        ),
        ("DNS lookup", "Tunnel DNS check failed."),
        (
            "DNS server",
            "The configured DNS server cannot use the tunnel.",
        ),
        (
            "No reachable uplink",
            "No physical route to the configured Outline server.",
        ),
        (
            "Missing ~/.env.vpn",
            "Missing ~/.env.vpn in your home directory.",
        ),
        (
            "Require root-owned",
            "Check root ownership and permissions on the Outline configuration.",
        ),
        (
            "Missing dependency",
            "A required system command is missing.",
        ),
        (
            "sslocal",
            "Check the installed sslocal binary and its TUN support.",
        ),
        (
            "Rollback incomplete",
            "Cleanup incomplete. Click to retry recovery.",
        ),
        (
            "already in use",
            "A required interface or routing table is already in use.",
        ),
    ]
    .into_iter()
    .find(|(needle, _)| line.contains(needle))
    .map(|(_, message)| message)
}

// Keep the authentication process and control pipe in this detached user
// worker. The privileged helper owns networking and rolls back on pipe EOF.
fn run(down: bool) -> Result<()> {
    let mut cmd = Command::new("/usr/bin/pkexec");
    cmd.arg("--disable-internal-agent")
        .arg(HELPER)
        .arg(if down { "down" } else { "up" });
    if !down {
        cmd.arg("--controlled");
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take();
    let (send, recv) = mpsc::channel();
    let out = child.stdout.take().unwrap();
    let protocol = thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(|v| v.ok()) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    let stderr = child.stderr.take().unwrap();
    let errors = thread::spawn(move || {
        BufReader::new(stderr)
            .lines()
            .map_while(|v| v.ok())
            .filter_map(|s| diagnostic(&s))
            .last()
    });
    let mut started = false;
    let mut cancelled = false;
    let mut commit_lock = None;
    let result = loop {
        if !down && commit_lock.is_none() {
            let lock = gate()?;
            if saved() == State::Disconnecting && !cancelled {
                cancelled = true;
                input.take();
                // Before START the helper cannot have mutated networking.
                if !started {
                    let _ = child.kill();
                }
            }
            if !cancelled && let Ok(msg) = recv.try_recv() {
                match msg.as_str() {
                    "AUTHORIZED" if !started => {
                        started = true;
                        if let Some(pipe) = &mut input {
                            let _ = pipe.write_all(b"START\n");
                        }
                    }
                    "READY" if started => {
                        if let Some(mut pipe) = input.take() {
                            let _ = pipe.write_all(b"COMMIT\n");
                        }
                        commit_lock = Some(lock);
                    }
                    _ => {}
                }
            }
        }
        if let Some(code) = child.try_wait()? {
            break code;
        }
        thread::sleep(Duration::from_millis(80));
    };
    drop(input);
    let _ = protocol.join();
    let message = errors.join().ok().flatten();
    if cancelled && !Path::new(SESSION).exists() {
        return Ok(());
    }
    if !result.success() {
        return fail(message.unwrap_or(match result.code() {
            Some(126) => "Authentication was dismissed. Click to retry.",
            Some(127) => "Authorization failed. Check the desktop polkit agent.",
            _ if down || cancelled => "Disconnect or rollback failed. Click to retry recovery.",
            _ => "Outline setup failed. Check the credentials, uplink and helper installation.",
        }));
    }
    if down && (Path::new(SESSION).exists() || Path::new(READY).exists()) {
        return fail("Session cleanup incomplete. Click to retry recovery.");
    }
    if !down && !verified() {
        return fail("Tunnel attachment could not be verified. Click to recover.");
    }
    Ok(())
}

pub fn worker(down: bool) -> Result<()> {
    use std::os::fd::AsFd;
    let stdin = std::io::stdin();
    let held = File::from(stdin.as_fd().try_clone_to_owned()?);
    let lock = file("operation.lock")?;
    if held.metadata()?.ino() != lock.metadata()?.ino() || !busy(&lock)? {
        return fail("Internal worker requires an active operation.");
    }
    held.try_lock()?;
    let outcome = run(down);
    let _gate = gate()?;
    let previous = saved();
    let final_state = match outcome {
        Ok(()) => observed(),
        Err(e) => State::Error(e.to_string()),
    };
    store(&final_state)?;
    if !down && previous == State::Disconnecting && final_state == State::Disconnected {
        // A fast cancellation may finish before the service observes either
        // intermediate state. Publish a distinct completion under the same gate.
        let dir = runtime()?;
        let mut marker = tempfile::NamedTempFile::new_in(&dir)?;
        writeln!(
            marker,
            "{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        )?;
        marker.persist(dir.join("last-cancel"))?;
    }
    Ok(())
}
