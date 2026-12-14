//! Notification activation uses verified desktop entries, exact window identity,
//! and application-supported tray/D-Bus activation. No display-name guessing.
pub(super) mod tray_host;
use super::model::NotificationParam;
use crate::{
    common::{Result, fail},
    workflows::runtime,
};
use gio::{
    glib::{self, variant::ToVariant},
    prelude::*,
};
use serde_json::Value;
use std::{cell::RefCell, collections::HashSet, fs, path::PathBuf, rc::Rc, time::Duration};

#[derive(Clone, Debug, Default)]
struct Identity {
    desktop: Option<String>,
    classes: Vec<String>,
    executable: Option<String>,
    dbus: bool,
    process: Option<Process>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Process {
    pid: u32,
    executable: PathBuf,
    start: String,
}
fn process(pid: u32) -> Option<Process> {
    let root = PathBuf::from(format!("/proc/{pid}"));
    let stat = fs::read_to_string(root.join("stat")).ok()?;
    // comm may contain spaces/parentheses: the numeric fields follow the last ')'.
    let fields: Vec<_> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    Some(Process {
        pid,
        executable: fs::read_link(root.join("exe")).ok()?,
        start: fields.get(19)?.to_string(),
    })
}
fn same_process(original: &Process, pid: u32) -> bool {
    process(pid).is_some_and(|p| {
        p.executable == original.executable && (pid != original.pid || p.start == original.start)
    })
}
fn desktop_id(value: &str) -> Option<String> {
    if value.is_empty() || value.contains(['/', '\\', '\0']) {
        return None;
    }
    // The application ID itself can end in ".desktop". Try the ID as
    // supplied by the protocol before accepting a complete filename.
    let id = format!("{value}.desktop");
    if gio::DesktopAppInfo::new(&id).is_some() {
        Some(id)
    } else if value.ends_with(".desktop") && gio::DesktopAppInfo::new(value).is_some() {
        Some(value.to_owned())
    } else {
        None
    }
}
fn resolve(desktop: &str, app_id: &str, source: Option<u32>) -> Identity {
    let desktop = desktop_id(desktop).or_else(|| desktop_id(app_id));
    let mut identity = Identity {
        desktop,
        process: source.and_then(process),
        ..Identity::default()
    };
    if let Some(app) = identity
        .desktop
        .as_deref()
        .and_then(gio::DesktopAppInfo::new)
    {
        if let Some(class) = app.startup_wm_class().filter(|s| !s.is_empty()) {
            identity.classes.push(class.to_string());
        }
        identity.classes.push(
            identity
                .desktop
                .as_ref()
                .unwrap()
                .strip_suffix(".desktop")
                .unwrap()
                .to_string(),
        );
        identity.executable = app
            .executable()
            .file_name()
            .map(|s| s.to_string_lossy().into_owned());
        identity.dbus = app.boolean("DBusActivatable");
    }
    if !app_id.is_empty()
        && !app_id.contains(['/', '\\', '\0'])
        && !identity.classes.iter().any(|c| c == app_id)
    {
        identity.classes.push(app_id.to_owned());
    }
    identity
}
fn class_matches(client: &Value, identity: &Identity) -> bool {
    identity.classes.iter().any(|class| {
        ["class", "initialClass"]
            .iter()
            .any(|key| client[key].as_str() == Some(class))
    })
}
fn matches(client: &Value, identity: &Identity) -> bool {
    if class_matches(client, identity) {
        return true;
    }
    // Exact sender process, or a helper of the same executable; never follow a
    // notify-send/portal/shell ancestor into an unrelated application's window.
    let Some(source) = &identity.process else {
        return false;
    };
    related_window(client, source)
}

// A Wayland window and the notification/tray connection can belong to
// different processes in the same application. Never match by basename alone.
fn related_window(client: &Value, source: &Process) -> bool {
    let Some(pid) = client["pid"].as_u64().and_then(|p| u32::try_from(p).ok()) else {
        return false;
    };
    same_process(source, source.pid)
        && (pid == source.pid
            || (same_process(source, pid)
                && (descends(source, source.pid, pid) || descends(source, pid, source.pid))))
}

fn descends(source: &Process, mut child: u32, ancestor: u32) -> bool {
    for _ in 0..8 {
        let Some(parent) = fs::read_to_string(format!("/proc/{child}/stat"))
            .ok()
            .and_then(|s| {
                s.rsplit_once(')')?
                    .1
                    .split_whitespace()
                    .nth(1)?
                    .parse::<u32>()
                    .ok()
            })
        else {
            break;
        };
        if parent == ancestor {
            return true;
        }
        if parent <= 1 || !same_process(source, parent) {
            break;
        }
        child = parent;
    }
    false
}

fn visible(client: &Value) -> bool {
    client["mapped"].as_bool().unwrap_or(true) && !client["hidden"].as_bool().unwrap_or(false)
}
fn select<'a>(clients: &'a Value, identity: &Identity) -> Option<&'a Value> {
    clients
        .as_array()?
        .iter()
        .filter(|c| visible(c) && matches(c, identity))
        .min_by_key(|c| {
            (
                !identity.process.as_ref().is_some_and(|p| {
                    c["pid"].as_u64() == Some(u64::from(p.pid)) && same_process(p, p.pid)
                }),
                c["focusHistoryID"].as_u64().unwrap_or(u64::MAX),
            )
        })
}
struct Windows {
    best: Option<Value>,
    multiple: bool,
    active: bool,
    hidden: bool,
}

// Both IPC and process provenance checks may touch the filesystem.
async fn windows(identity: &Identity) -> Result<Windows> {
    let identity = identity.clone();
    gio::spawn_blocking(move || {
        let clients = runtime::hypr(&["clients"]).map_err(|e| e.to_string())?;
        let mut found = Windows {
            best: select(&clients, &identity).cloned(),
            multiple: false,
            active: false,
            hidden: false,
        };
        let mut count = 0;
        for client in clients
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| matches(c, &identity))
        {
            if visible(client) {
                count += 1;
                found.active |= client["focusHistoryID"] == 0;
            } else {
                found.hidden = true;
            }
        }
        found.multiple = count > 1;
        Ok::<_, String>(found)
    })
    .await
    .map_err(|_| "Window worker failed")?
    .map_err(Into::into)
}

fn address(client: &Value) -> Result<String> {
    let s = client["address"].as_str().ok_or("Window has no address")?;
    if !s.starts_with("0x") || s.len() <= 2 || !s[2..].bytes().all(|b| b.is_ascii_hexdigit()) {
        return fail("Invalid window address");
    }
    Ok(s.to_owned())
}
async fn present(client: Value, identity: &Identity, target: Option<Placement>) -> Result<bool> {
    let identity = identity.clone();
    gio::spawn_blocking(move || {
        match target {
            Some(target) => restore(&client, &identity, &target),
            None => focus(&client, &identity),
        }
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|_| "Focus worker failed")?
    .map_err(Into::into)
}
fn focus_command(addr: &str) -> String {
    format!("hl.dispatch(hl.dsp.focus({{window='address:{addr}'}}))")
}
fn focus(client: &Value, identity: &Identity) -> Result<bool> {
    let addr = address(client)?;
    let current = runtime::hypr(&["clients"])?;
    if !current
        .as_array()
        .into_iter()
        .flatten()
        .any(|c| c["address"].as_str() == Some(&addr) && visible(c) && matches(c, identity))
    {
        return Ok(false);
    }
    runtime::eval(&focus_command(&addr))?;
    Ok(true)
}

#[derive(Clone, Debug)]
struct Placement {
    workspace: i64,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}
fn placement(monitors: &Value) -> Option<Placement> {
    let m = monitors.as_array()?.iter().find(|m| m["focused"] == true)?;
    let scale = m["scale"].as_f64().filter(|s| *s > 0.)?;
    let mut w = m["width"].as_f64()? / scale;
    let mut h = m["height"].as_f64()? / scale;
    if m["transform"].as_i64().unwrap_or(0) % 2 != 0 {
        std::mem::swap(&mut w, &mut h);
    }
    let r = |index| m["reserved"][index].as_f64().unwrap_or(0.);
    Some(Placement {
        workspace: m["activeWorkspace"]["id"].as_i64()?,
        x: m["x"].as_f64()? + r(0),
        y: m["y"].as_f64()? + r(1),
        width: (w - r(0) - r(2)).max(1.),
        height: (h - r(1) - r(3)).max(1.),
    })
}
fn restore(client: &Value, identity: &Identity, target: &Placement) -> Result<bool> {
    let addr = address(client)?;
    let clients = runtime::hypr(&["clients"])?;
    let Some(current) = clients
        .as_array()
        .into_iter()
        .flatten()
        .find(|c| c["address"].as_str() == Some(&addr) && matches(c, identity) && visible(c))
    else {
        return Ok(false);
    };
    runtime::eval(&restore_command(&addr, &current["size"], target))?;
    Ok(true)
}
fn restore_command(addr: &str, size: &Value, target: &Placement) -> String {
    let w = size[0]
        .as_f64()
        .unwrap_or(target.width)
        .clamp(1., target.width);
    let h = size[1]
        .as_f64()
        .unwrap_or(target.height)
        .clamp(1., target.height);
    let x = (target.x + (target.width - w) / 2.).round() as i64;
    let y = (target.y + (target.height - h) / 2.).round() as i64;
    let window = runtime::lua(&format!("address:{addr}"));
    // One compositor request, with the exact address on every operation. No
    // global rules and no focus-dependent "active window" geometry commands.
    format!(
        "hl.dispatch(hl.dsp.window.float({{window={window},action='on'}})); hl.dispatch(hl.dsp.window.move({{window={window},workspace={},follow=false}})); hl.dispatch(hl.dsp.window.resize({{window={window},x={},y={},exact=true}})); hl.dispatch(hl.dsp.window.move({{window={window},x={x},y={y},exact=true}})); hl.dispatch(hl.dsp.focus({{window={window}}}))",
        target.workspace,
        w.round() as i64,
        h.round() as i64
    )
}
async fn request(
    bus: &gio::DBusConnection,
    destination: &str,
    path: &str,
    interface: &str,
    method: &str,
    args: Option<&glib::Variant>,
) -> Option<glib::Variant> {
    bus.call_future(
        Some(destination),
        path,
        interface,
        method,
        args,
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        1000,
    )
    .await
    .ok()
}
async fn owner_pid(bus: &gio::DBusConnection, name: &str) -> Option<u32> {
    request(
        bus,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "GetConnectionUnixProcessID",
        Some(&(name,).to_variant()),
    )
    .await?
    .child_value(0)
    .get()
}
async fn tray(bus: &gio::DBusConnection, identity: &Identity) -> Option<(String, String, String)> {
    let mut found = Vec::new();
    for iface in [
        "org.kde.StatusNotifierWatcher",
        "org.freedesktop.StatusNotifierWatcher",
    ] {
        let Some(reply) = request(
            bus,
            iface,
            "/StatusNotifierWatcher",
            "org.freedesktop.DBus.Properties",
            "Get",
            Some(&(iface, "RegisteredStatusNotifierItems").to_variant()),
        )
        .await
        else {
            continue;
        };
        let Some(items) = reply
            .child_value(0)
            .as_variant()
            .and_then(|v| v.get::<Vec<String>>())
        else {
            continue;
        };
        for item in items {
            let (name, path) = item
                .find('/')
                .map_or((item.as_str(), "/StatusNotifierItem"), |index| {
                    (&item[..index], &item[index..])
                });
            if !gio::dbus_is_name(name) || !glib::Variant::is_object_path(path) {
                continue;
            }
            let Some(dest) = tray_host::owner(bus, name).await else {
                continue;
            };
            let name = dest.as_str();
            let Some(pid) = owner_pid(bus, name).await else {
                continue;
            };
            for iface in [
                "org.kde.StatusNotifierItem",
                "org.freedesktop.StatusNotifierItem",
            ] {
                let Some(reply) = request(
                    bus,
                    name,
                    path,
                    "org.freedesktop.DBus.Properties",
                    "Get",
                    Some(&(iface, "Id").to_variant()),
                )
                .await
                else {
                    continue;
                };
                // Fetch only identity, never potentially huge icon pixmaps.
                let id = reply
                    .child_value(0)
                    .as_variant()
                    .and_then(|value| value.get::<String>())
                    .unwrap_or_default();
                let proc_match = identity
                    .process
                    .as_ref()
                    .is_some_and(|p| p.pid == pid && same_process(p, pid));
                let exact_id = !id.is_empty() && identity.classes.contains(&id);
                if proc_match || exact_id {
                    found.push((name.to_owned(), path.to_owned(), iface.to_owned()));
                }
                break;
            }
        }
        break;
    }
    found.sort();
    found.dedup();
    if found.len() == 1 { found.pop() } else { None }
}
fn service(identity: &Identity) -> Option<(String, String)> {
    if !identity.dbus {
        return None;
    }
    let name = identity.desktop.as_deref()?.strip_suffix(".desktop")?;
    if !gio::dbus_is_name(name) || name.starts_with(':') {
        return None;
    }
    Some((
        name.to_owned(),
        format!("/{}", name.replace('.', "/").replace('-', "_")),
    ))
}
fn process_running(identity: &Identity) -> bool {
    let Some(exe) = &identity.executable else {
        return identity.process.is_some();
    };
    // A wrapper does not identify the application process. Without an owned
    // activation endpoint, decline a new launch rather than risk a duplicate.
    if [
        "env",
        "sh",
        "bash",
        "zsh",
        "flatpak",
        "gtk-launch",
        "xdg-open",
        "arch",
    ]
    .contains(&exe.as_str())
    {
        return true;
    }
    fs::read_dir("/proc")
        .ok()
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .any(|e| {
            e.file_name()
                .to_string_lossy()
                .parse::<u32>()
                .ok()
                .and_then(process)
                .is_some_and(|p| p.executable.file_name().is_some_and(|s| s == exe.as_str()))
        })
}

#[derive(Default)]
pub struct Activator {
    busy: Rc<RefCell<HashSet<String>>>,
}
struct Pending {
    key: String,
    busy: Rc<RefCell<HashSet<String>>>,
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.busy.borrow_mut().remove(&self.key);
    }
}
impl Activator {
    pub async fn activate(
        &self,
        bus: &gio::DBusConnection,
        notification: &NotificationParam,
    ) -> Result<bool> {
        self.activate_after(bus, notification, false).await
    }
    pub async fn activate_after(
        &self,
        bus: &gio::DBusConnection,
        notification: &NotificationParam,
        native: bool,
    ) -> Result<bool> {
        glib::future_with_timeout(Duration::from_secs(6), self.run(bus, notification, native))
            .await
            .unwrap_or(Ok(false))
    }
    async fn run(
        &self,
        bus: &gio::DBusConnection,
        notification: &NotificationParam,
        native: bool,
    ) -> Result<bool> {
        let desktop = notification.desktop_entry.clone();
        let app_id = notification.app_id.clone();
        let source = if notification.sender.is_empty() {
            None
        } else {
            owner_pid(bus, &notification.sender).await
        };
        let name = notification.app_name.clone();
        let identity = gio::spawn_blocking(move || {
            let mut identity = resolve(&desktop, &app_id, source);
            // A display name alone must never authorize a launch. Accept a
            // unique installed name only when the sender executable agrees.
            if identity.desktop.is_none()
                && identity.classes.is_empty()
                && !name.is_empty()
                && let Some(proc) = &identity.process
            {
                let mut entries = gio::AppInfo::all().into_iter().filter(|a| {
                    a.name().eq_ignore_ascii_case(&name)
                        && a.executable().file_name() == proc.executable.file_name()
                });
                if let Some(app) = entries.next()
                    && entries.next().is_none()
                    && let Some(id) = app.id()
                {
                    identity = resolve(id.as_str(), "", source);
                }
            }
            identity
        })
        .await
        .map_err(|_| "Identity worker failed")?;
        let key = identity
            .desktop
            .clone()
            .or_else(|| identity.classes.first().cloned())
            .unwrap_or_else(|| notification.sender.clone());
        if key.is_empty() || !self.busy.borrow_mut().insert(key.clone()) {
            return Ok(false);
        }
        let _pending = Pending {
            key,
            busy: self.busy.clone(),
        };
        super::trace::mark("activation_begin", notification.id);
        let initial = windows(&identity).await?;
        let contextual = native && source.is_some();
        // A default action may select a different sibling window. Let a
        // matching focus event win over our generic focus-history ranking.
        let ambiguous = contextual && initial.multiple;
        if !ambiguous && let Some(client) = initial.best.as_ref() {
            let result = present(client.clone(), &identity, None).await?;
            if result {
                super::trace::mark("activation_focused", notification.id);
            }
            return Ok(result);
        }
        if identity.desktop.is_none() && identity.process.is_none() {
            return Ok(false);
        }
        let Some(target) = gio::spawn_blocking(|| {
            runtime::hypr(&["monitors"])
                .ok()
                .and_then(|m| placement(&m))
        })
        .await
        .ok()
        .flatten() else {
            return Ok(false);
        };
        let connection = gio::SocketClient::new()
            .connect_future(&gio::UnixSocketAddress::new(&runtime::socket(true)?))
            .await?;
        let events = gio::DataInputStream::new(&connection.input_stream());
        // Subscribe before the final snapshot. Only wait when a live sender
        // needs to choose a sibling or map a window after ActionInvoked.
        let mut latest = windows(&identity).await?;
        if contextual && (ambiguous || latest.best.is_none()) {
            glib::future_with_timeout(Duration::from_millis(500), async {
                while !latest.active && (ambiguous || latest.best.is_none()) {
                    if !window_changed(&events).await? {
                        break;
                    }
                    latest = windows(&identity).await?;
                }
                Ok::<_, Box<dyn std::error::Error>>(())
            })
            .await
            .unwrap_or(Ok(()))?;
        }
        if ambiguous && latest.active {
            return Ok(true);
        }
        if let Some(client) = latest.best {
            let restore = contextual && initial.best.is_none();
            return present(client, &identity, restore.then_some(target)).await;
        }
        let tray = tray(bus, &identity).await;
        let service = service(&identity);
        let service_owned = if let Some((name, _)) = &service {
            owner_pid(bus, name).await.is_some()
        } else {
            false
        };
        // Endpoint discovery is asynchronous. Revalidate before issuing a
        // toggle or launch, including after a native-action timeout.
        let current = windows(&identity).await?;
        if let Some(client) = current.best {
            return present(client, &identity, None).await;
        }
        let restored;
        if let Some((name, path, iface)) = tray {
            if request(
                bus,
                &name,
                &path,
                &iface,
                "Activate",
                Some(
                    &(
                        (target.x + target.width / 2.) as i32,
                        (target.y + target.height / 2.) as i32,
                    )
                        .to_variant(),
                ),
            )
            .await
            .is_none()
            {
                return Ok(false);
            }
            restored = true;
        } else if service_owned {
            let (name, path) = service.unwrap();
            let mut platform = std::collections::HashMap::<String, glib::Variant>::new();
            if let Some(token) = &notification.activation_token {
                platform.insert("activation-token".into(), token.to_variant());
                platform.insert("desktop-startup-id".into(), token.to_variant());
            }
            if request(
                bus,
                &name,
                &path,
                "org.freedesktop.Application",
                "Activate",
                Some(&(platform,).to_variant()),
            )
            .await
            .is_none()
            {
                return Ok(false);
            }
            restored = true;
        } else {
            if contextual || current.hidden {
                return Ok(false);
            }
            let copied = identity.clone();
            if gio::spawn_blocking(move || process_running(&copied))
                .await
                .unwrap_or(true)
            {
                return Ok(false);
            }
            let Some(desktop) = identity.desktop.clone() else {
                return Ok(false);
            };
            let app = gio::DesktopAppInfo::new(&desktop).ok_or("Desktop entry disappeared")?;
            let context = gio::AppLaunchContext::new();
            if let Some(token) = &notification.activation_token {
                context.setenv("XDG_ACTIVATION_TOKEN", token);
                context.setenv("DESKTOP_STARTUP_ID", token);
            }
            // GIO owns cancellable asynchronous D-Bus/exec activation, so a
            // timeout cannot leave a blocked launch worker that starts later.
            app.launch_uris_future(&[], Some(&context)).await?;
            restored = false;
        }
        let id = notification.id;
        let result = glib::future_with_timeout(Duration::from_secs(5), async {
            loop {
                let copied = identity.clone();
                let placement = target.clone();
                let found = gio::spawn_blocking(move || -> std::result::Result<bool, String> {
                    let clients = runtime::hypr(&["clients"]).map_err(|e| e.to_string())?;
                    let Some(client) = select(&clients, &copied) else {
                        return Ok(false);
                    };
                    (if restored {
                        restore(client, &copied, &placement)
                    } else {
                        focus(client, &copied)
                    })
                    .map_err(|e| e.to_string())
                })
                .await
                .map_err(|_| "Window worker failed")??;
                if found {
                    return Ok::<_, Box<dyn std::error::Error>>(true);
                }
                if !window_changed(&events).await? {
                    return Ok(false);
                }
            }
        })
        .await;
        let _ = connection.close(gio::Cancellable::NONE);
        let success = result.unwrap_or(Ok(false))?;
        if success {
            super::trace::mark("activation_focused", id);
        }
        Ok(success)
    }
}

async fn window_changed(events: &gio::DataInputStream) -> Result<bool> {
    while let Some(line) = events
        .read_line_utf8_future(glib::Priority::DEFAULT)
        .await?
    {
        if [
            "openwindow>>",
            "activewindowv2>>",
            "movewindowv2>>",
            "changefloatingmode>>",
            "windowtitlev2>>",
        ]
        .iter()
        .any(|event| line.starts_with(event))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn exact_identity_and_most_recent_visible_window_only() {
        let id = Identity {
            classes: vec!["org.example.App".into()],
            ..Identity::default()
        };
        let clients = json!([
            {"class":"org.example.App-other","mapped":true,"hidden":false,"focusHistoryID":0},
            {"class":"org.example.App","mapped":true,"hidden":true,"focusHistoryID":0},
            {"class":"org.example.App","mapped":true,"hidden":false,"focusHistoryID":3,"address":"0x123"},
            {"class":"org.example.App","mapped":true,"hidden":false,"focusHistoryID":1,"address":"0x456"}
        ]);
        assert_eq!(select(&clients, &id).unwrap()["address"], "0x456");
        assert!(desktop_id("../../bin/sh").is_none());
        assert!(address(&json!({"address":"0x123; evil"})).is_err());
    }
    #[test]
    fn monitor_rotation_scale_origin_and_reserved_areas() {
        let p = placement(&json!([{"focused":true,"scale":1.5,"width":1200.,"height":1920.,"transform":1,"x":-1280.,"y":100.,"reserved":[10.,40.,20.,5.],"activeWorkspace":{"id":7}}])).unwrap();
        assert_eq!(
            (p.x, p.y, p.width, p.height, p.workspace),
            (-1270., 140., 1250., 755., 7)
        );
    }
}

#[cfg(test)]
mod protocol_tests {
    use super::*;
    #[test]
    #[ignore = "cargo test --test desktop notifications::protocol_fixture -- --ignored"]
    fn notification_protocol_fixture_activation() {
        assert_eq!(
            std::env::var("ARCH_NOTIFICATION_FIXTURE").as_deref(),
            Ok("1")
        );
        let context = glib::MainContext::default();
        context.block_on(async {
            let bus = gio::bus_get_future(gio::BusType::Session).await.unwrap();
            let activator = Rc::new(Activator::default());
            for hint in [
                "org.example.fixture.desktop",
                "org.example.fixture.desktop.desktop",
            ] {
                let id = resolve(hint, "", None);
                assert_eq!(
                    id.desktop.as_deref(),
                    Some("org.example.fixture.desktop.desktop")
                );
                assert!(
                    id.classes
                        .contains(&"org.example.fixture.desktop".to_owned())
                );
            }
            for case in [
                "current",
                "other",
                "multiple",
                "context",
                "tray",
                "dbus",
                "launch",
                "unknown",
                "rapid",
                "unsupported",
            ] {
                bus.call_future(
                    Some("org.arch.NotificationTest"),
                    "/test",
                    "org.arch.NotificationTest",
                    "Configure",
                    Some(&(case,).to_variant()),
                    None,
                    gio::DBusCallFlags::NONE,
                    1000,
                )
                .await
                .unwrap();
                let hints = std::collections::HashMap::from([(
                    "desktop-entry",
                    (if case == "launch" {
                        "org.example.LaunchFixture"
                    } else if case == "unknown" {
                        ""
                    } else {
                        "org.example.NotificationFixture"
                    })
                    .to_variant(),
                )]);
                let args = (
                    "Display name is deliberately unrelated",
                    0u32,
                    "",
                    "Test",
                    "",
                    Vec::<String>::new(),
                    hints,
                    -1i32,
                )
                    .to_variant();
                let mut param = NotificationParam::from_dbus_args(&args).unwrap();
                param.id = 41;
                param.sender = if case == "unknown" {
                    String::new()
                } else {
                    "org.arch.NotificationTest".into()
                };
                let start = std::time::Instant::now();
                let result = if case == "context" {
                    activator.activate_after(&bus, &param, true).await.unwrap()
                } else if case == "rapid" {
                    let bus2 = bus.clone();
                    let p = param.clone();
                    let manager = activator.clone();
                    let duplicate =
                        context.spawn_local(async move { manager.activate(&bus2, &p).await });
                    let second = activator.activate(&bus, &param).await.unwrap();
                    let first = duplicate.await.unwrap().unwrap();
                    assert!(
                        first ^ second,
                        "in-flight app activation must be deduplicated"
                    );
                    first || second
                } else {
                    activator.activate(&bus, &param).await.unwrap()
                };
                let reply = bus
                    .call_future(
                        Some("org.arch.NotificationTest"),
                        "/test",
                        "org.arch.NotificationTest",
                        "State",
                        None,
                        None,
                        gio::DBusCallFlags::NONE,
                        1000,
                    )
                    .await
                    .unwrap();
                let state: Value = serde_json::from_str(&reply.child_get::<String>(0)).unwrap();
                assert_eq!(
                    result,
                    !matches!(case, "unknown" | "unsupported"),
                    "{case}: {state}"
                );
                let code = state["calls"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|v| v.as_str())
                    .filter(|s| s.starts_with("/eval"))
                    .collect::<Vec<_>>()
                    .join(";");
                if ["current", "other", "multiple", "launch"].contains(&case) {
                    assert!(
                        !code.contains("window.float"),
                        "visible/new windows retain compositor rules"
                    );
                }
                if ["tray", "dbus", "rapid"].contains(&case) {
                    assert!(
                        code.contains("window.float")
                            && code.contains("workspace=7")
                            && code.contains("x=-965,y=278"),
                        "targeted usable-area restoration: {code}"
                    );
                    assert_eq!(state["activations"], 1);
                }
                if case == "context" {
                    assert!(
                        code.is_empty(),
                        "already focused by original action: {code}"
                    );
                    assert_eq!(state["activations"], 0);
                }
                if case == "multiple" {
                    assert!(
                        code.contains("address:0x222")
                            && !code.contains("address:0x111")
                            && !code.contains("address:0x333")
                    );
                }
                if case == "launch" {
                    assert_eq!(state["launches"], 1);
                }
                if case == "unsupported" {
                    assert_eq!(state["launches"], 0);
                    assert!(start.elapsed() < Duration::from_secs(7));
                }
                eprintln!(
                    "FIXTURE {case} success={result} elapsed={:?}",
                    start.elapsed()
                );
            }
        });
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;
    #[test]
    #[ignore = "requires ARCH_NOTIFY_LIVE_TEST=1; briefly focuses existing desktop windows"]
    fn notification_live_existing_windows() {
        assert_eq!(std::env::var("ARCH_NOTIFY_LIVE_TEST").as_deref(), Ok("1"));
        let original = runtime::hypr(&["activewindow"]).unwrap();
        let clients = runtime::hypr(&["clients"]).unwrap();
        let original_identity = Identity {
            classes: vec![original["class"].as_str().unwrap().into()],
            ..Identity::default()
        };
        let context = glib::MainContext::default();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            context.block_on(async {
                let bus = gio::bus_get_future(gio::BusType::Session).await.unwrap();
                let manager = Activator::default();
                let other = clients
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|c| {
                        visible(c)
                            && c["workspace"]["id"] != original["workspace"]["id"]
                            && c["fullscreen"] == 0
                    })
                    .unwrap();
                let selected = std::env::var("ARCH_NOTIFY_LIVE_CLASSES").ok();
                let targets = if let Some(list) = &selected {
                    list.split(',')
                        .map(|class| {
                            clients
                                .as_array()
                                .unwrap()
                                .iter()
                                .find(|c| visible(c) && c["class"] == class)
                                .expect("test window must already exist")
                        })
                        .collect::<Vec<_>>()
                } else {
                    vec![&original, other, &original, other, &original]
                };
                for client in targets {
                    let args = (
                        "unrelated display",
                        0u32,
                        "",
                        "",
                        "",
                        Vec::<String>::new(),
                        std::collections::HashMap::from([(
                            "app-id",
                            client["class"].as_str().unwrap().to_variant(),
                        )]),
                        -1i32,
                    )
                        .to_variant();
                    let param = NotificationParam::from_dbus_args(&args).unwrap();
                    let start = std::time::Instant::now();
                    assert!(manager.activate(&bus, &param).await.unwrap());
                    let after = runtime::hypr(&["activewindow"]).unwrap();
                    let duration = start.elapsed().as_secs_f64() * 1000.;
                    assert_eq!(after["address"], client["address"]);
                    assert_eq!(after["workspace"]["id"], client["workspace"]["id"]);
                    assert_eq!(after["floating"], client["floating"]);
                    eprintln!(
                        "LIVE focus class={} elapsed_ms={duration:.3} workspace={} floating={}",
                        client["class"], after["workspace"]["id"], after["floating"]
                    );
                }
            })
        }));
        let _ = focus(&original, &original_identity);
        result.unwrap();
    }
}
