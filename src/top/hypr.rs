//! Reuse Arch's instance selection and IPC transport; never spawn hyprctl.
use super::process::{Identity, identity};
use crate::{
    common::{Result, fail},
    workflows::runtime,
};
use std::{io::Read, os::unix::net::UnixStream};

#[derive(Clone, Debug)]
pub struct Window {
    pub id: Identity,
    pub address: String,
    pub workspace: i64,
    pub class: String,
    pub floating: bool,
    pub focus_rank: i64,
}
/// Wait on the event socket and refresh client identities only when a window
/// event arrives. The worker owns the socket and publishes the newest list.
pub fn listen(mut publish: impl FnMut(Vec<Window>)) {
    use rustix::event::{PollFd, PollFlags, poll};
    use std::{thread, time::Duration};

    while super::running() {
        let Ok(mut stream) = runtime::socket(true).and_then(|p| Ok(UnixStream::connect(p)?)) else {
            thread::park_timeout(Duration::from_secs(2));
            continue;
        };
        if stream.set_nonblocking(true).is_err() {
            return;
        }
        let Ok(windows) = clients() else {
            thread::park_timeout(Duration::from_secs(2));
            continue;
        };
        publish(windows);
        let mut pending = Vec::new();
        let mut bytes = [0; 8192];
        while super::running() {
            let mut fd = [PollFd::new(&stream, PollFlags::IN)];
            if poll(&mut fd, None).is_err() {
                break;
            }
            let mut dirty = false;
            let connected = loop {
                match stream.read(&mut bytes) {
                    Ok(0) => break false,
                    Ok(n) => {
                        pending.extend_from_slice(&bytes[..n]);
                        let mut complete = 0;
                        for line in pending.split_inclusive(|b| *b == b'\n') {
                            if line.last() != Some(&b'\n') {
                                break;
                            }
                            complete += line.len();
                            dirty |= [
                                b"openwindow".as_slice(),
                                b"closewindow",
                                b"movewindow",
                                b"changefloatingmode",
                                b"activewindow",
                                b"changegroup",
                                b"togglegroup",
                                b"minimize",
                                b"fullscreen",
                            ]
                            .iter()
                            .any(|name| line.starts_with(name));
                        }
                        pending.drain(..complete);
                        if pending.len() > 65536 {
                            pending.clear();
                            dirty = true;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break true,
                    Err(_) => break false,
                }
            };
            if !connected {
                break;
            }
            if dirty {
                match clients() {
                    Ok(windows) => publish(windows),
                    Err(_) => break,
                }
            }
        }
        publish(Vec::new());
        thread::park_timeout(Duration::from_secs(2));
    }
}

fn clients() -> Result<Vec<Window>> {
    let clients = runtime::request("j/clients")?;
    Ok(clients
        .as_array()
        .ok_or("Invalid Hyprland clients")?
        .iter()
        .filter_map(|w| {
            let pid = u32::try_from(w["pid"].as_u64()?).ok()?;
            Some(Window {
                id: identity(pid)?,
                address: w["address"].as_str()?.into(),
                workspace: w["workspace"]["id"].as_i64()?,
                class: w["class"].as_str().unwrap_or("").into(),
                floating: w["floating"].as_bool().unwrap_or(false),
                focus_rank: w["focusHistoryID"]
                    .as_i64()
                    .filter(|rank| *rank >= 0)
                    .unwrap_or(i64::MAX),
            })
        })
        .collect())
}
pub fn focus(window: &Window) -> Result<()> {
    if identity(window.id.pid) != Some(window.id) {
        return fail("Window process exited");
    }
    // Revalidate address AND PID against the compositor immediately before focus.
    if !clients()?
        .iter()
        .any(|w| w.id == window.id && w.address == window.address)
    {
        return fail("Window closed or moved to a different process");
    }
    if window.address.len() <= 2
        || !window.address.starts_with("0x")
        || !window.address[2..].chars().all(|c| c.is_ascii_hexdigit())
    {
        return fail("Invalid window address");
    }
    let socket = runtime::socket(false)?;
    // Current Hyprland uses Lua dispatch. Older releases accept the legacy
    // focuswindow selector. Both focus the address across workspace boundaries.
    let reply = runtime::socket_reply(
        &socket,
        &format!(
            "/dispatch hl.dsp.focus({{window=\"address:{}\"}})",
            window.address
        ),
    )?;
    if matches!(reply.trim(), "ok" | "") {
        return Ok(());
    }
    let reply = runtime::socket_reply(
        &socket,
        &format!("/dispatch focuswindow address:{}", window.address),
    )?;
    if reply.trim() != "ok" {
        return fail(reply);
    }
    Ok(())
}
