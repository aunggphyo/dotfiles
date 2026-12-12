//! Transport for the Rust-backed Spotlight menus. The model stays off disk,
//! including clipboard previews. The socket lives in a user-only directory.
use super::runtime::*;
use crate::common::{Result, fail};
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Default, Serialize)]
pub struct Row {
    pub label: String,
    pub detail: String,
    pub icon: &'static str,
    pub group: String,
    pub keys: Vec<String>,
    pub active: bool,
    pub screens: Vec<[f64; 4]>,
    pub management: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    #[serde(skip)]
    pub value: String,
}

impl Row {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            ..Self::default()
        }
    }
}

#[derive(Deserialize)]
struct Request {
    action: String,
    index: Option<usize>,
    text: Option<String>,
}

pub fn pick(kind: &str, load: impl FnMut() -> Result<Vec<Row>>) -> Result<Option<Row>> {
    open(
        kind,
        || None,
        load,
        |_, _| fail("Unsupported Spotlight action"),
    )
}

pub fn open(
    kind: &str,
    watch_path: impl FnOnce() -> Option<PathBuf>,
    mut load: impl FnMut() -> Result<Vec<Row>>,
    mut edit: impl FnMut(&str, Option<&Row>) -> Result<()>,
) -> Result<Option<Row>> {
    let shell = config()?.join("quickshell/spotlight_menus/shell.qml");
    let supports_watch_metadata = shell.with_file_name("motion/PopupRows.qml").is_file();
    let startup = lock("spotlight-menus")?;
    let directory = tempfile::tempdir_in(runtime()?)?;
    let path = directory.path().join("menu");
    let listener = UnixListener::bind(&path)?;
    listener.set_nonblocking(true)?;
    let opened = match popup_command("spotlightMenus", serde_json::json!([kind, path]))? {
        Some(opened) => Some(opened),
        None if !shell.with_file_name("motion/PopupCommand.qml").is_file() => {
            let ipc = Command::new("qs")
                .args(["ipc", "-p"])
                .arg(&shell)
                .args(["call", "spotlightMenus", "toggle", kind])
                .arg(&path)
                .stderr(Stdio::null())
                .output()?;
            ipc.status
                .success()
                .then(|| String::from_utf8_lossy(&ipc.stdout).trim() != "false")
        }
        None => None,
    };
    let mut child = if let Some(opened) = opened {
        if !opened {
            return Ok(None);
        }
        None
    } else {
        Some(
            Command::new("qs")
                .args(["-n", "-p"])
                .arg(shell)
                .env("ARCH_SPOTLIGHT_SOCKET", &path)
                .env("ARCH_SPOTLIGHT_MENU", kind)
                .env("ARCH_MENUS_PRELOAD", "1")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .spawn()?,
        )
    };

    let result = (|| {
        let Some(socket) = connect(listener, child.as_mut())? else {
            return Ok(None);
        };
        drop(startup);
        crate::notify::trace::mark("spotlight-component-connected", 0);
        let mut input = BufReader::new(socket);
        let watch_path = supports_watch_metadata.then(watch_path).flatten();
        let mut rows = load()?;
        crate::notify::trace::mark("spotlight-model-ready", 0);
        send(&rows, watch_path.as_deref(), input.get_mut())?;
        let mut message = String::new();
        while input.read_line(&mut message)? != 0 {
            let request: Request = serde_json::from_str(&message)?;
            let index = request.index.filter(|&index| index < rows.len());
            match request.action.as_str() {
                "apply" if kind != "shortcuts" => {
                    return Ok(index.map(|index| rows.swap_remove(index)));
                }
                "copy-text" if kind == "emoji" => {
                    return Ok(request.text.and_then(|text| {
                        text.split_whitespace().next().map(|word| Row {
                            value: word.into(),
                            ..Row::default()
                        })
                    }));
                }
                "delete" if kind == "clipboard" && index.is_some() => {
                    edit("delete", index.map(|index| &rows[index]))?;
                }
                "clear" if kind == "clipboard" => edit("clear", None)?,
                "refresh" if matches!(kind, "clipboard" | "emoji") => {}
                _ => return fail("Invalid Spotlight menu request"),
            }
            rows = load()?;
            send(&rows, watch_path.as_deref(), input.get_mut())?;
            message.clear();
        }
        Ok(None)
    })();

    // The connection belongs to the request. Keep the shell and its
    // delegates available for the next shortcut without retaining clipboard data.
    if let Some(mut child) = child {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
    result
}

pub(super) fn connect(
    listener: UnixListener,
    mut child: Option<&mut Child>,
) -> Result<Option<UnixStream>> {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let mut fds = [PollFd::new(&listener, PollFlags::IN)];
        let timeout = Timespec {
            tv_sec: 0,
            tv_nsec: 50_000_000,
        };
        match poll(&mut fds, Some(&timeout)) {
            Ok(0) | Err(rustix::io::Errno::INTR) => {}
            Ok(_) => return Ok(Some(listener.accept()?.0)),
            Err(error) => return Err(error.into()),
        }
        if let Some(child) = child.as_deref_mut()
            && let Some(status) = child.try_wait()?
        {
            return if status.success() {
                Ok(None)
            } else {
                fail("Popup could not start")
            };
        }
        if Instant::now() >= deadline {
            return fail("Popup did not connect");
        }
    }
}

fn send(rows: &[Row], watch_path: Option<&Path>, socket: &mut UnixStream) -> Result<()> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Snapshot<'a> {
        rows: &'a [Row],
        watch_path: &'a Path,
    }
    let mut data = match watch_path {
        Some(watch_path) => serde_json::to_vec(&Snapshot { rows, watch_path })?,
        None => serde_json::to_vec(rows)?,
    };
    data.push(b'\n');
    // Dismissing while the backend builds the model is a normal cancellation.
    match socket.write_all(&data) {
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset
            ) =>
        {
            Ok(())
        }
        result => Ok(result?),
    }
}
