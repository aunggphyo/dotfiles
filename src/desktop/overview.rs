//! Workspace overview model and Hyprland event stream.
use super::window_order::WindowOrder;
use crate::{common::Result, workflows::runtime};
use serde_json::{Value, json};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    io::{self, BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    sync::mpsc,
    time::Duration,
};

fn workspace(window: &Value) -> i64 {
    window["workspace"]["id"].as_i64().unwrap_or(0)
}

fn order(window: &Value) -> WindowOrder {
    WindowOrder::new(
        workspace(window),
        window["at"][0].as_i64().unwrap_or(0),
        window["at"][1].as_i64().unwrap_or(0),
        window["stableId"].as_str().unwrap_or(""),
        window["address"].as_str().unwrap_or(""),
    )
}

// Preserve the unfiltered one-shot CLI for existing callers.
pub fn snapshot() -> Result<()> {
    let mut clients = runtime::hypr(&["clients"])?;
    if let Some(rows) = clients.as_array_mut() {
        rows.sort_by_cached_key(order);
    }
    println!(
        "{}",
        json!({"clients": clients, "monitors": runtime::hypr(&["monitors"])?})
    );
    Ok(())
}

fn stack_key(window: &Value) -> (bool, bool, Reverse<i64>) {
    (
        window["pinned"] == true,
        window["floating"] == true,
        Reverse(window["focusHistoryID"].as_i64().unwrap_or(0)),
    )
}

fn model(clients: &[Value], monitors: &[Value]) -> Value {
    let mut windows: Vec<_> = clients
        .iter()
        .filter(|w| {
            workspace(w) > 0
                && w["mapped"] != false
                && w["hidden"] != true
                && w["address"].is_string()
        })
        .collect();
    windows.sort_by_cached_key(|w| order(w));
    let occupied: BTreeSet<_> = windows.iter().map(|w| workspace(w)).collect();
    let next = occupied.last().copied().unwrap_or(0) + 1;
    let mut visible = BTreeMap::new();
    for monitor in monitors {
        let active = monitor["activeWorkspace"]["id"].as_i64().unwrap_or(0);
        let empty = if active > 0 && !occupied.contains(&active) {
            active
        } else {
            next
        };
        let ids: Vec<_> = occupied.iter().copied().chain([empty]).collect();
        visible.insert(monitor["id"].to_string(), ids);
    }

    let addresses: Vec<_> = windows.iter().map(|w| &w["address"]).collect();
    let by_address: BTreeMap<_, _> = windows
        .iter()
        .map(|w| (w["address"].as_str().unwrap(), *w))
        .collect();
    // Equal priorities retain the compositor's live toplevel order in Qt.
    let mut priorities: Vec<_> = windows.iter().map(|w| stack_key(w)).collect();
    priorities.sort_unstable();
    priorities.dedup();
    let stack: BTreeMap<_, _> = by_address
        .iter()
        .map(|(address, w)| (address, priorities.binary_search(&stack_key(w)).unwrap()))
        .collect();
    json!({
        "occupied": occupied, "visible": visible, "addresses": addresses,
        "byAddress": by_address, "stack": stack, "monitors": monitors,
    })
}

fn relevant(line: &str) -> bool {
    let Some((name, data)) = line.split_once(">>") else {
        return false;
    };
    (name == "custom" && data == "arch-window-order")
        || [
            "openwindow",
            "closewindow",
            "movewindow",
            "workspace",
            "focusedmon",
            "monitor",
            "activewindow",
            "changefloatingmode",
            "fullscreen",
            "configreloaded",
            "windowtitle",
            "moveworkspace",
            "openlayer",
            "closelayer",
            "pin",
            "togglegroup",
            "moveintogroup",
            "moveoutofgroup",
        ]
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

pub fn watch() -> Result<()> {
    // Subscribe before reading the first model. One queued refresh covers any
    // number of changes while the compositor is answering a request.
    let events = UnixStream::connect(runtime::socket(true)?)?;
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        for line in BufReader::new(events).lines().map_while(io::Result::ok) {
            if relevant(&line)
                && matches!(tx.try_send(()), Err(mpsc::TrySendError::Disconnected(_)))
            {
                break;
            }
        }
    });

    let mut previous = Vec::new();
    let mut out = io::stdout().lock();
    loop {
        let clients = runtime::hypr(&["clients"])?;
        let monitors = runtime::hypr(&["monitors"])?;
        let data = model(
            clients.as_array().ok_or("Invalid clients")?,
            monitors.as_array().ok_or("Invalid monitors")?,
        );
        let bytes = serde_json::to_vec(&data)?;
        if previous != bytes {
            out.write_all(&bytes)?;
            out.write_all(b"\n")?;
            out.flush()?;
            previous = bytes;
        }
        if rx.recv().is_err() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(24));
        let _ = rx.try_recv();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overview_compacts_workspaces_and_keeps_one_empty_tile_per_monitor() {
        let clients = json!([
            {"address":"0xc","workspace":{"id":7},"at":[0,0]},
            {"address":"0xb","workspace":{"id":2},"at":[50,0],"floating":true},
            {"address":"0xa","workspace":{"id":2},"at":[10,0],"pinned":true},
            {"address":"0xd","workspace":{"id":1},"hidden":true},
            {"address":"0xe","workspace":{"id":3},"mapped":false},
            {"address":"0xf","workspace":{"id":-1}}
        ]);
        let monitors =
            json!([{"id":0,"activeWorkspace":{"id":4}},{"id":2,"activeWorkspace":{"id":2}}]);
        let view = model(clients.as_array().unwrap(), monitors.as_array().unwrap());
        assert_eq!(view["occupied"], json!([2, 7]));
        assert_eq!(view["visible"]["0"], json!([2, 7, 4]));
        assert_eq!(view["visible"]["2"], json!([2, 7, 8]));
        assert_eq!(view["addresses"], json!(["0xa", "0xb", "0xc"]));
        assert_eq!(view["stack"], json!({"0xc":0,"0xb":1,"0xa":2}));
        assert_eq!(
            model(&[], monitors.as_array().unwrap())["visible"]["0"],
            json!([4])
        );
    }

    #[test]
    fn overview_filters_compositor_events() {
        for event in [
            "workspacev2>>4,4",
            "monitoraddedv2>>1",
            "custom>>arch-window-order",
            "windowtitlev2>>abc,title",
        ] {
            assert!(relevant(event));
        }
        assert!(!relevant("custom>>other"));
        assert!(!relevant("submap>>resize"));
    }
}
