use super::*;
use std::{
    io::ErrorKind,
    os::{
        fd::{FromRawFd, OwnedFd},
        unix::process::CommandExt,
    },
};

fn start(pid: u32) -> io::Result<String> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat"))?;
    stat.rsplit_once(')')
        .and_then(|(_, tail)| tail.split_whitespace().nth(19))
        .map(str::to_owned)
        .ok_or_else(|| io::Error::other("Invalid process identity."))
}

pub fn spawn(role: &str, token: &str) -> Result<()> {
    let mut cmd = Command::new("/proc/self/exe");
    cmd.args([role, token])
        .env_clear()
        .env("PATH", PATH)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() < 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        });
    }
    let mut child = cmd.spawn()?;
    let pid = child.id();
    let record = if role == "watch" { "watcher" } else { "client" };
    let result = (|| publish(record, format!("{pid} {}\n", start(pid)?)))();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

pub fn await_owner(record: &str, token: &str) -> Result<()> {
    let pid = std::process::id();
    let identity = format!("{pid} {}", start(pid)?);
    for _ in 0..100 {
        ensure(read("token")? == token, "Session changed.")?;
        if read(record).is_ok_and(|s| s == identity) {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(50));
    }
    Err("Session process was not registered.".into())
}

pub fn client(token: &str) -> Result<()> {
    await_owner("client", token)?;
    Err(command("sslocal")
        .args([
            "-c",
            "/run/outline-vpn/config.json",
            "-U",
            "--protocol",
            "tun",
            "--tun-interface-name",
            "tun0",
            "--tun-interface-address",
            "10.255.0.1/24",
            "--outbound-fwmark",
            "51888",
        ])
        .exec()
        .into())
}

fn identity(record: &str) -> Result<(u32, String)> {
    let data = read(record)?;
    let (pid, start) = data
        .split_once(' ')
        .ok_or("Invalid session process record.")?;
    Ok((pid.parse()?, start.into()))
}
pub fn attached() -> Result<bool> {
    let (pid, expected) = identity("client")?;
    if start(pid)? != expected {
        return Ok(false);
    }
    let mut info = fs::read_dir(format!("/proc/{pid}/fdinfo"))?;
    let tun = info.any(|entry| {
        entry
            .ok()
            .and_then(|e| fs::read_to_string(e.path()).ok())
            .is_some_and(|v| {
                v.lines()
                    .any(|l| l.strip_prefix("iff:").is_some_and(|s| s.trim() == "tun0"))
            })
    });
    if !tun {
        return Ok(false);
    }
    let addresses = ip(&["-j", "-4", "addr", "show", "dev", "tun0"])?;
    Ok(addresses[0]["addr_info"].as_array().is_some_and(|a| {
        a.iter()
            .any(|v| v["local"] == "10.255.0.1" && v["prefixlen"] == 24)
    }))
}

fn stop(record: &str) -> Result<()> {
    if !state(record).try_exists()? {
        return Ok(());
    }
    let (pid, expected) = identity(record)?;
    if pid == std::process::id() {
        return Ok(());
    }
    let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    if raw < 0 {
        let e = io::Error::last_os_error();
        if e.raw_os_error() == Some(libc::ESRCH) {
            return Ok(());
        }
        return Err(e.into());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw as i32) };
    match start(pid) {
        Ok(s) if s == expected => {}
        Ok(_) => return Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    }
    for (sig, ms) in [(libc::SIGTERM, 4000), (libc::SIGKILL, 2000)] {
        if unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                fd.as_raw_fd(),
                sig,
                std::ptr::null::<libc::siginfo_t>(),
                0,
            )
        } < 0
        {
            let e = io::Error::last_os_error();
            if e.raw_os_error() == Some(libc::ESRCH) {
                return Ok(());
            }
            return Err(e.into());
        }
        let mut poll = libc::pollfd {
            fd: fd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        if unsafe { libc::poll(&mut poll, 1, ms) } > 0 {
            return Ok(());
        }
    }
    Err("Session process did not exit.".into())
}

pub fn firewall_exists() -> Result<bool> {
    let v: Value = serde_json::from_str(&run("nft", &["-j", "list", "tables"])?)?;
    Ok(v["nftables"]
        .as_array()
        .ok_or("Invalid nft response.")?
        .iter()
        .any(|v| v["table"]["family"] == "inet" && v["table"]["name"] == "outline_vpn"))
}

pub fn restore() -> Result<()> {
    if !Path::new(STATE).try_exists()? {
        eprintln!("VPN already down.");
        return Ok(());
    }
    if let Err(e) = fs::remove_file(READY)
        && e.kind() != ErrorKind::NotFound
    {
        return Err(e.into());
    }
    let mut records = Vec::new();
    for entry in fs::read_dir(STATE)? {
        let entry = entry?;
        if let Some(sequence) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.strip_prefix("op."))
        {
            records.push((sequence.parse::<usize>()?, entry.path()));
        }
    }
    records.sort();
    for (_, record) in records.iter().rev() {
        let data = fs::read_to_string(record)?;
        let args: Vec<_> = data
            .strip_suffix('\0')
            .ok_or("Incomplete routing journal.")?
            .split('\0')
            .collect();
        let out = command("ip").args(args).output()?;
        if !out.status.success() {
            let error = String::from_utf8_lossy(&out.stderr);
            ensure(
                [
                    "No such process",
                    "No such file or directory",
                    "Cannot find device",
                    "No such device",
                ]
                .iter()
                .any(|message| error.contains(message)),
                &format!("ip deletion failed: {error}"),
            )?;
        }
        fs::remove_file(record)?;
    }
    stop("watcher")?;
    stop("client")?;
    let tun = Path::new("/sys/class/net/tun0/ifindex");
    if state("ifindex").try_exists()? && tun.try_exists()? {
        ensure(
            read("ifindex")? != fs::read_to_string(tun)?.trim(),
            "Original tun0 is still attached. Retaining firewall.",
        )?;
    }
    if state("firewall").try_exists()? && firewall_exists()? {
        let current: Value = serde_json::from_str(&run(
            "nft",
            &["-j", "list", "table", "inet", "outline_vpn"],
        )?)?;
        let token = read("token")?;
        ensure(
            current["nftables"]
                .as_array()
                .is_some_and(|a| a.iter().any(|v| v["table"]["comment"] == token)),
            "Firewall ownership changed. Recovery state retained.",
        )?;
        run("nft", &["delete", "table", "inet", "outline_vpn"])?;
    }
    for family in ["4", "6"] {
        let name = format!("main{family}");
        if state(&name).try_exists()?
            && read(&name)?
                != run(
                    "ip",
                    &[
                        &format!("-{family}"),
                        "route",
                        "show",
                        "table",
                        "main",
                        "default",
                    ],
                )?
                .trim_end()
        {
            eprintln!("IPv{family} defaults changed externally during the session.");
        }
    }
    fs::remove_dir_all(STATE)?;
    eprintln!("VPN down.");
    Ok(())
}
