mod config;
mod firewall;
mod network;
mod session;

use serde_json::{Value, json};
use std::{
    env,
    fs::{self, File},
    io::{self, Write},
    os::{fd::AsRawFd, unix::fs::PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const STATE: &str = "/run/outline-vpn";
const READY: &str = "/run/outline-vpn.ready";
const PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/bin";
fn ensure(ok: bool, msg: &str) -> Result<()> {
    if ok { Ok(()) } else { Err(msg.into()) }
}
fn state(key: &str) -> PathBuf {
    Path::new(STATE).join(key)
}
fn read(key: &str) -> Result<String> {
    Ok(fs::read_to_string(state(key))?.trim_end().into())
}
fn publish(key: &str, bytes: impl AsRef<[u8]>) -> Result<()> {
    fs::write(state("pending"), bytes)?;
    Ok(fs::rename(state("pending"), state(key))?)
}
fn command(name: &str) -> Command {
    let mut cmd = Command::new(name);
    cmd.env_clear()
        .env("PATH", PATH)
        .env("LC_ALL", "C")
        .stdin(Stdio::null());
    cmd
}
fn run(name: &str, args: &[&str]) -> Result<String> {
    let out = command(name)
        .args(args)
        .output()
        .map_err(|e| format!("{name}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{name} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )
        .into());
    }
    Ok(String::from_utf8(out.stdout)?)
}
fn ip(args: &[&str]) -> Result<Value> {
    Ok(serde_json::from_str(&run("ip", args)?)?)
}
fn lock() -> Result<File> {
    let f = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open("/run/outline-vpn.lock")?;
    f.lock()?;
    Ok(f)
}
fn line() -> Result<String> {
    let mut s = String::new();
    io::stdin().read_line(&mut s)?;
    Ok(s)
}
fn setup(controlled: bool) -> Result<()> {
    let cancelled = Arc::new(AtomicBool::new(false));
    for sig in [libc::SIGHUP, libc::SIGTERM, libc::SIGINT] {
        signal_hook::flag::register(sig, cancelled.clone())?;
    }
    let commit = if controlled {
        writeln!(io::stdout(), "AUTHORIZED")?;
        io::stdout().flush()?;
        ensure(line()? == "START\n", "Startup cancelled.")?;
        let flag = cancelled.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let ok = line().is_ok_and(|s| s == "COMMIT\n");
            if !ok {
                flag.store(true, Ordering::SeqCst);
            }
            let _ = tx.send(ok);
        });
        Some(rx)
    } else {
        None
    };
    let _lock = lock()?;
    ensure(
        !Path::new(STATE).exists(),
        "Session state exists. Run outline-vpn down before reconnecting.",
    )?;
    fs::create_dir(STATE)?;
    let result = (|| {
        let exit_ip = network::connect(&cancelled)?;
        if let Some(rx) = commit {
            writeln!(io::stdout(), "READY")?;
            io::stdout().flush()?;
            loop {
                ensure(!cancelled.load(Ordering::SeqCst), "Startup cancelled.")?;
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(true) => break,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                    _ => return Err("Startup cancelled.".into()),
                }
            }
        }
        ensure(!cancelled.load(Ordering::SeqCst), "Startup cancelled.")?;
        fs::write(
            state("ready"),
            format!("{}\n{}\n", read("client")?, read("ifindex")?),
        )?;
        fs::set_permissions(state("ready"), fs::Permissions::from_mode(0o644))?;
        fs::rename(state("ready"), READY)?;
        eprintln!("VPN connected. Observed tunnel exit IP: {exit_ip}");
        Ok(())
    })();
    if result.is_err()
        && let Err(e) = session::restore()
    {
        eprintln!("Rollback incomplete: {e}");
    }
    result
}
fn entry() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    ensure(
        unsafe { libc::geteuid() } == 0,
        "Run outline-vpn with sudo or pkexec.",
    )?;
    unsafe {
        libc::umask(0o077);
    }
    let limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    ensure(
        unsafe { libc::setrlimit(libc::RLIMIT_CORE, &limit) } == 0,
        "Could not disable core dumps.",
    )?;
    match args.as_slice() {
        ["up"] => setup(false),
        ["up", "--controlled"] => setup(true),
        ["down"] => {
            let _lock = lock()?;
            session::restore()
        }
        ["watch", token] => network::watch(token),
        ["client", token] => session::client(token),
        _ => Err("Usage: outline-vpn up | down".into()),
    }
}
fn main() {
    if let Err(e) = entry() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
