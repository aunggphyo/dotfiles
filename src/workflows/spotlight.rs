//! Transport for the Rust-backed Spotlight menus. The model stays off disk,
//! including clipboard previews. The socket lives in a user-only directory.
use super::runtime::*;
use crate::common::{Result, fail};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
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

// Row indexes always refer to the original action list, even in a filtered view.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Snapshot<'a> {
    rows: &'a [Row],
    keys: Vec<String>,
    groups: BTreeMap<&'a str, Vec<usize>>,
    watch_path: Option<&'a Path>,
}

pub(super) fn snapshot<'a>(
    kind: &str,
    rows: &'a [Row],
    watch_path: Option<&'a Path>,
) -> Result<Snapshot<'a>> {
    let mut occurrences = HashMap::new();
    let mut keys = Vec::with_capacity(rows.len());
    let mut groups = BTreeMap::<&str, Vec<usize>>::new();
    for (index, row) in rows.iter().enumerate() {
        let base = if kind == "emoji" {
            row.label.clone()
        } else if row.key.is_empty() {
            serde_json::to_string(&(&row.label, &row.detail, &row.group, &row.keys))?
        } else {
            row.key.clone()
        };
        let ordinal = occurrences.entry(base.clone()).or_insert(0usize);
        let key = serde_json::to_string(&(base, *ordinal))?;
        *ordinal += 1;
        keys.push(key);
        if kind == "emoji" {
            groups.entry(&row.group).or_default().push(index);
            if row.active {
                groups.entry("Recent").or_default().push(index);
            }
        }
    }
    Ok(Snapshot {
        rows,
        keys,
        groups,
        watch_path,
    })
}

struct SearchIndex(Vec<String>);

impl SearchIndex {
    fn new(rows: &[Row]) -> Self {
        Self(
            rows.iter()
                .map(|row| {
                    format!(
                        "{} {} {} {} {}",
                        row.label,
                        row.detail,
                        row.group,
                        row.keys.join("+"),
                        row.keys.join(" ")
                    )
                    .to_lowercase()
                })
                .collect(),
        )
    }

    fn matches(&self, query: &str) -> Vec<usize> {
        let query = query.to_lowercase();
        let words: Vec<_> = query.split_whitespace().collect();
        self.0
            .iter()
            .enumerate()
            .filter_map(|(index, text)| {
                words
                    .iter()
                    .all(|word| text.contains(word))
                    .then_some(index)
            })
            .collect()
    }
}

#[derive(Serialize)]
struct Matches<'a> {
    query: &'a str,
    indices: Vec<usize>,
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
        let watch_path = watch_path();
        let mut rows = load()?;
        crate::notify::trace::mark("spotlight-model-ready", 0);
        send(
            &snapshot(kind, &rows, watch_path.as_deref())?,
            input.get_mut(),
        )?;
        let mut search = SearchIndex::new(&rows);
        let mut message = String::new();
        while input.read_line(&mut message)? != 0 {
            let request: Request = serde_json::from_str(&message)?;
            message.clear();
            let index = request.index.filter(|&index| index < rows.len());
            match request.action.as_str() {
                "search" => {
                    let query = request.text.as_deref().unwrap_or_default();
                    send(
                        &Matches {
                            query,
                            indices: search.matches(query),
                        },
                        input.get_mut(),
                    )?;
                    continue;
                }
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
            search = SearchIndex::new(&rows);
            send(
                &snapshot(kind, &rows, watch_path.as_deref())?,
                input.get_mut(),
            )?;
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

fn send(model: &impl Serialize, socket: &mut UnixStream) -> Result<()> {
    let mut data = serde_json::to_vec(model)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spotlight_search_preserves_action_indices_and_matches_all_terms() {
        let rows = [
            Row::new("Other"),
            Row {
                label: "Café".into(),
                detail: "Launch".into(),
                group: "Apps".into(),
                keys: vec!["Super".into(), "A".into()],
                value: "hidden".into(),
                ..Row::default()
            },
            Row::new("Café"),
        ];
        let search = SearchIndex::new(&rows);
        assert_eq!(search.matches("CAFÉ"), [1, 2]);
        assert_eq!(search.matches(" apps  Super+A launch "), [1]);
        assert_eq!(search.matches("Super A"), [1]);
        assert!(search.matches("hidden").is_empty());
        assert!(search.matches("other café").is_empty());
    }

    #[test]
    fn spotlight_groups_and_duplicate_keys_keep_original_order() {
        let rows = [
            Row {
                group: "Flags".into(),
                active: true,
                ..Row::new("🏁")
            },
            Row::new("🙂"),
            Row::new("🙂"),
        ];
        let model = snapshot("emoji", &rows, None).unwrap();
        assert_eq!(model.groups["Recent"], [0]);
        assert_eq!(model.groups["Flags"], [0]);
        assert_ne!(model.keys[1], model.keys[2]);
        assert_eq!(model.groups[""], [1, 2]);
    }
}
