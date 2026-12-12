//! Transport for the Rust-backed Spotlight menus. The model stays off disk,
//! including clipboard previews. The socket lives in a user-only directory.
use super::runtime::*;
use crate::common::{Result, fail};
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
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
    open(kind, load, |_, _| fail("Unsupported Spotlight action"))
}

pub fn open(
    kind: &str,
    mut load: impl FnMut() -> Result<Vec<Row>>,
    mut edit: impl FnMut(&str, Option<&Row>) -> Result<()>,
) -> Result<Option<Row>> {
    let shell = config()?.join("quickshell/spotlight_menus/shell.qml");
    let startup = lock("spotlight-menus")?;
    if Command::new("qs")
        .args(["ipc", "-p"])
        .arg(&shell)
        .args(["call", "spotlightMenus", "close"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?
        .success()
    {
        return Ok(None);
    }

    let directory = tempfile::tempdir_in(runtime()?)?;
    let path = directory.path().join("menu");
    let listener = UnixListener::bind(&path)?;
    listener.set_nonblocking(true)?;
    let mut child = Command::new("qs")
        .args(["-p"])
        .arg(shell)
        .env("ARCH_SPOTLIGHT_SOCKET", path)
        .env("ARCH_SPOTLIGHT_MENU", kind)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()?;

    let result = (|| {
        let Some(socket) = connect(listener, &mut child)? else {
            return Ok(None);
        };
        drop(startup);
        let mut input = BufReader::new(socket);
        let mut rows = load()?;
        send(&rows, input.get_mut())?;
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
                _ => return fail("Invalid Spotlight menu request"),
            }
            rows = load()?;
            send(&rows, input.get_mut())?;
            message.clear();
        }
        Ok(None)
    })();

    // A normal selection closes the socket first so QML can release focus
    // before the caller applies the selected action.
    if result.is_err() {
        let _ = child.kill();
    }
    if child.wait()?.success() || result.is_err() {
        result
    } else {
        fail("Spotlight menu exited unsuccessfully")
    }
}

fn connect(listener: UnixListener, child: &mut Child) -> Result<Option<UnixStream>> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match listener.accept() {
            Ok((socket, _)) => return Ok(Some(socket)),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(error.into()),
        }
        if let Some(status) = child.try_wait()? {
            return if status.success() {
                Ok(None)
            } else {
                fail("Spotlight menu could not start")
            };
        }
        if Instant::now() >= deadline {
            return fail("Spotlight menu did not connect");
        }
        sleep(10);
    }
}

fn send(rows: &[Row], socket: &mut UnixStream) -> Result<()> {
    let mut data = serde_json::to_vec(rows)?;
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
