//! The existing Waybar status stream hosts one primary-click handler per bus.
//! No desktop launch fallback: the clicked item is already running.
use super::*;

const NAME: &str = "org.arch.Waybar.Tray";
const XML: &str = r#"<node><interface name="org.arch.Waybar.Tray">
    <method name="Activate"><arg type="s" direction="in"/><arg type="s" direction="in"/>
    <arg type="s" direction="in"/><arg type="(ii)" direction="in"/></method>
</interface></node>"#;

pub(crate) fn register(bus: &gio::DBusConnection) -> Option<(gio::RegistrationId, gio::OwnerId)> {
    let iface = gio::DBusNodeInfo::for_xml(XML)
        .ok()?
        .lookup_interface(NAME)?;
    let busy = Rc::new(RefCell::new(HashSet::new()));
    let reg = bus
        .register_object("/org/arch/Waybar/Tray", &iface)
        .method_call(move |bus, sender, _, _, _, args, inv| {
            inv.return_value(None);
            let Some(sender) = sender.map(str::to_owned) else {
                return;
            };
            let (name, path, iface, coords) =
                args.get::<(String, String, String, (i32, i32))>().unwrap();
            if !gio::dbus_is_name(&name)
                || !glib::Variant::is_object_path(&path)
                || !matches!(
                    iface.as_str(),
                    "org.kde.StatusNotifierItem" | "org.freedesktop.StatusNotifierItem"
                )
            {
                return;
            }
            let busy = busy.clone();
            glib::spawn_future_local(async move {
                let Some(pid) = owner_pid(&bus, &sender).await else {
                    return;
                };
                if owner(&bus, &format!("org.arch.Waybar.Tooltips.p{pid}"))
                    .await
                    .as_deref()
                    != Some(&sender)
                {
                    return;
                }
                // Pin the unique connection so a replacement owner cannot receive a stale click.
                let Some(dest) = owner(&bus, &name).await else {
                    return;
                };
                let key = format!("{dest}{path}");
                if !busy.borrow_mut().insert(key.clone()) {
                    return;
                }
                let _pending = Pending { key, busy };
                let item = Item {
                    name,
                    dest,
                    path,
                    iface,
                    coords,
                };
                let _ =
                    glib::future_with_timeout(Duration::from_secs(6), item.activate(&bus)).await;
            });
        })
        .build()
        .ok()?;
    let id = gio::bus_own_name_on_connection(
        bus,
        NAME,
        gio::BusNameOwnerFlags::NONE,
        |_, _| {},
        |_, _| {},
    );
    Some((reg, id))
}

async fn owner(bus: &gio::DBusConnection, name: &str) -> Option<String> {
    if gio::dbus_is_unique_name(name) {
        return Some(name.to_owned());
    }
    request(
        bus,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "GetNameOwner",
        Some(&(name,).to_variant()),
    )
    .await?
    .child_value(0)
    .get()
}

struct Item {
    name: String,
    dest: String,
    path: String,
    iface: String,
    coords: (i32, i32),
}

impl Item {
    async fn native(&self, bus: &gio::DBusConnection) {
        request(
            bus,
            &self.dest,
            &self.path,
            &self.iface,
            "Activate",
            Some(&self.coords.to_variant()),
        )
        .await;
    }
    async fn property(&self, bus: &gio::DBusConnection, key: &str) -> String {
        request(
            bus,
            &self.dest,
            &self.path,
            "org.freedesktop.DBus.Properties",
            "Get",
            Some(&(&self.iface, key).to_variant()),
        )
        .await
        .and_then(|r| r.child_value(0).as_variant()?.get())
        .unwrap_or_default()
    }
    async fn activate(&self, bus: &gio::DBusConnection) {
        let Some(source) = owner_pid(bus, &self.dest).await.and_then(process) else {
            return self.native(bus).await;
        };
        let mut identity = TrayIdentity {
            source,
            app: Identity::default(),
        };
        // Most applications own the window directly. Don't wait on their UI
        // thread for properties before focusing an existing window.
        match snapshot(&identity, None).await {
            Ok(Outcome::Focused) => return,
            Err(_) => return self.native(bus).await,
            _ => {}
        }
        // Capture the clicked monitor before consulting any potentially slow item.
        let listener = listen().await;
        let id = self.property(bus, "Id").await;
        let desktop = self.property(bus, "DesktopEntry").await;
        let name = self.name.clone();
        let path = self.path.trim_start_matches('/').replace('/', ".");
        let Ok(mut metadata) = gio::spawn_blocking(move || {
            for candidate in [desktop, id, name, path] {
                if let Some(entry) = desktop_id(&candidate) {
                    return resolve(&entry, "", None);
                }
            }
            Identity::default()
        })
        .await
        else {
            return self.native(bus).await;
        };
        // A desktop application may own its application bus name on a
        // different connection from the SNI helper.
        if let Some((app, _)) = service(&metadata)
            && let Some(pid) = owner_pid(bus, &app).await
        {
            metadata.process = process(pid);
        }
        identity.app = metadata;
        let Ok((connection, target)) = listener else {
            if !matches!(snapshot(&identity, None).await, Ok(Outcome::Focused)) {
                self.native(bus).await;
            }
            return;
        };
        let events = gio::DataInputStream::new(&connection.input_stream());
        // Subscribe before the final snapshot. Only a newly mapped window
        // may be placed, never an existing tile on an inactive workspace.
        let restoration = match snapshot(&identity, None).await {
            Ok(Outcome::Focused) => return,
            Ok(Outcome::Waiting(size)) => Restoration { target, size },
            Err(_) => return self.native(bus).await,
        };
        self.native(bus).await;
        while let Ok(Outcome::Waiting(_)) = snapshot(&identity, Some(&restoration)).await {
            if !window_changed(&events).await.unwrap_or(false) {
                break;
            }
        }
    }
}

async fn listen() -> Result<(gio::SocketConnection, Placement)> {
    let socket = runtime::socket(true)?;
    let connection = gio::SocketClient::new()
        .connect_future(&gio::UnixSocketAddress::new(&socket))
        .await?;
    let target = gio::spawn_blocking(|| {
        runtime::request("j/monitors")
            .ok()
            .and_then(|m| placement(&m))
    })
    .await
    .map_err(|_| "Monitor worker failed")?
    .ok_or("No focused monitor")?;
    Ok((connection, target))
}

#[derive(Clone)]
struct TrayIdentity {
    source: Process,
    app: Identity,
}
fn candidate(c: &Value, id: &TrayIdentity) -> bool {
    let Some(pid) = c["pid"].as_u64().and_then(|n| u32::try_from(n).ok()) else {
        return false;
    };
    let source = &id.source;
    if pid == source.pid {
        return true; // apply already revalidated the owner and start time
    }
    if same_process(source, pid)
        && (descends(source, pid, source.pid) || descends(source, source.pid, pid))
    {
        return true;
    }
    // A desktop class alone can collide across unrelated clients.
    class_matches(c, &id.app)
        && id
            .app
            .process
            .as_ref()
            .is_some_and(|app| app.pid == pid && same_process(app, pid))
}

enum Outcome {
    Focused,
    Waiting(Option<Value>),
}
#[derive(Clone)]
struct Restoration {
    target: Placement,
    size: Option<Value>,
}
async fn snapshot(id: &TrayIdentity, target: Option<&Restoration>) -> Result<Outcome> {
    let id = id.clone();
    let target = target.cloned();
    gio::spawn_blocking(move || apply(&id, target.as_ref()).map_err(|e| e.to_string()))
        .await
        .map_err(|_| "Tray worker failed")?
        .map_err(Into::into)
}
fn apply(id: &TrayIdentity, target: Option<&Restoration>) -> Result<Outcome> {
    let socket = runtime::socket(false)?;
    let clients: Value = serde_json::from_str(&runtime::socket_reply(&socket, "j/clients")?)?;
    let source = &id.source;
    if !same_process(source, source.pid) {
        return fail("Stale tray owner");
    }
    let Some(client) = clients
        .as_array()
        .ok_or("Invalid client list")?
        .iter()
        .filter(|c| candidate(c, id))
        .min_by_key(|c| {
            (
                !visible(c),
                c["pid"] != source.pid,
                !class_matches(c, &id.app),
                c["focusHistoryID"].as_u64().unwrap_or(u64::MAX),
            )
        })
    else {
        return Ok(Outcome::Waiting(None));
    };
    if !visible(client) {
        let size = &client["size"];
        return Ok(Outcome::Waiting(
            (size[0].as_u64().unwrap_or(0) > 1 && size[1].as_u64().unwrap_or(0) > 1)
                .then(|| size.clone()),
        ));
    }
    let addr = address(client)?;
    let code = if let Some(restore) = target {
        restore_command(
            &addr,
            restore.size.as_ref().unwrap_or(&client["size"]),
            &restore.target,
        )
    } else {
        format!("hl.dispatch(hl.dsp.focus({{window='address:{addr}'}}))")
    };
    // Once a visible window was selected, never send a second toggle even
    // if the compositor disconnects before acknowledging the dispatch.
    match runtime::socket_reply(&socket, &format!("/eval {code}")) {
        Ok(reply) if reply.trim().is_empty() || reply.trim() == "ok" => {}
        Ok(reply) => eprintln!("Tray focus failed for {addr}: {reply}"),
        Err(err) => eprintln!("Tray focus failed for {addr}: {err}"),
    }
    Ok(Outcome::Focused)
}
