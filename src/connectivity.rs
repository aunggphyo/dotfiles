//! NetworkManager and BlueZ models for the resident connectivity popup.
mod popup;
use crate::{
    bus,
    common::{Result, fail},
    workflows::runtime,
};
use gio::{
    DBusConnection,
    glib::{
        self, Variant, VariantDict,
        variant::{ObjectPath, ToVariant},
    },
    prelude::*,
};
use popup::{Request, Ticket};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap, HashSet},
    io::{self, Write},
    os::fd::AsFd,
    process::Command,
    rc::Rc,
    time::Duration,
};

const NM: &str = "org.freedesktop.NetworkManager";
const NM_ROOT: &str = "/org/freedesktop/NetworkManager";
const SETTINGS: &str = "/org/freedesktop/NetworkManager/Settings";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const WIFI: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const DEVICE_STATE_UNAVAILABLE: u32 = 20;
const WIFI_CREATE_CAPABILITIES: u32 = 0x40 | 0x80; // AP or ad-hoc
const AP: &str = "org.freedesktop.NetworkManager.AccessPoint";
const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
const BLUEZ: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const BT_DEVICE: &str = "org.bluez.Device1";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

pub fn main(args: &[String]) -> Result<()> {
    if let [mode, kind] = args
        && matches!(kind.as_str(), "network" | "bluetooth")
        && mode == "--indicator"
    {
        return indicator(kind);
    }
    if matches!(args, [flag] if flag == "--help" || flag == "-h") {
        println!("Usage: arch connectivity network|bluetooth");
        return Ok(());
    }
    let [kind] = args else {
        return fail("Usage: arch connectivity network|bluetooth");
    };
    if !matches!(kind.as_str(), "network" | "bluetooth") {
        return fail("Usage: arch connectivity network|bluetooth");
    }
    let [monitors, cursor, layers] = runtime::popup_geometry()?;
    crate::waybar::battery::dismiss_competing_panels(&layers);
    use crate::waybar::popup;
    let anchor = popup::placement(&monitors, &cursor, &layers)?;
    let request = json!([
        kind,
        anchor.screen,
        anchor.distance,
        anchor.left(popup::CONNECTIVITY_WIDTH),
        anchor.bottom
    ]);
    let _lock = runtime::lock("connectivity-popup")?;
    if runtime::popup_command("connectivity", request.clone())?.is_some() {
        return Ok(());
    }
    // Use the login host even on the first request after a restart, so a
    // standalone popup cannot race the login instance for its control socket.
    let status = Command::new("qs")
        .args(["-d", "-n", "-p"])
        .arg(runtime::config()?.join("quickshell/spotlight_menus/shell.qml"))
        .env("ARCH_MENUS_PRELOAD", "1")
        .status()?;
    if !status.success() {
        return fail(format!("Could not open connectivity popup: {status}"));
    }
    if runtime::wait_for_popup("connectivity", request, Duration::from_secs(3))? {
        Ok(())
    } else {
        fail("Connectivity popup did not initialize")
    }
}

fn prop<T: glib::variant::FromVariant>(dict: &VariantDict, key: &str) -> T
where
    T: Default,
{
    dict.lookup::<T>(key).ok().flatten().unwrap_or_default()
}

fn path(dict: &VariantDict, key: &str) -> String {
    dict.lookup::<ObjectPath>(key)
        .ok()
        .flatten()
        .map(String::from)
        .unwrap_or_default()
}

fn paths(dict: &VariantDict, key: &str) -> Vec<ObjectPath> {
    prop(dict, key)
}

type Settings = HashMap<String, HashMap<String, Variant>>;
type Managed = BTreeMap<ObjectPath, HashMap<String, HashMap<String, Variant>>>;

fn wifi_snapshot(conn: &DBusConnection) -> Result<Value> {
    let root = bus::properties(conn, NM, NM_ROOT, NM)?;
    let networking: bool = prop(&root, "NetworkingEnabled");
    let wifi: bool = prop(&root, "WirelessEnabled");
    let hardware: bool = prop(&root, "WirelessHardwareEnabled");
    let mut active_profiles = BTreeMap::new();
    for object in paths(&root, "ActiveConnections") {
        if let Ok(p) = bus::properties(conn, NM, &object, ACTIVE) {
            active_profiles.insert(path(&p, "Connection"), object.to_string());
        }
    }
    let mut saved = BTreeMap::<(Vec<u8>, bool), String>::new();
    let mut vpn = Vec::new();
    if let Ok(response) = bus::call(
        conn,
        NM,
        SETTINGS,
        "org.freedesktop.NetworkManager.Settings",
        "ListConnections",
        None,
    ) {
        for profile in response
            .child_value(0)
            .get::<Vec<ObjectPath>>()
            .unwrap_or_default()
        {
            let Ok(response) = bus::call(
                conn,
                NM,
                &profile,
                "org.freedesktop.NetworkManager.Settings.Connection",
                "GetSettings",
                None,
            ) else {
                continue;
            };
            let Some(settings) = response.child_value(0).get::<Settings>() else {
                continue;
            };
            let Some(connection) = settings.get("connection") else {
                continue;
            };
            let kind = connection.get("type").and_then(Variant::str).unwrap_or("");
            if matches!(kind, "vpn" | "wireguard") {
                let title = connection.get("id").and_then(Variant::str).unwrap_or("VPN");
                vpn.push(json!({"key":profile.as_str(),"name":title,"active":active_profiles.get(profile.as_str())}));
            }
            if let Some(ssid) = settings
                .get("802-11-wireless")
                .and_then(|p| p.get("ssid"))
                .and_then(Variant::get::<Vec<u8>>)
            {
                saved.insert(
                    (ssid, settings.contains_key("802-11-wireless-security")),
                    profile.to_string(),
                );
            }
        }
    }
    vpn.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    let mut adapters = Vec::new();
    let mut ethernet = Vec::new();
    let mut can_create = false;
    let mut networks: BTreeMap<(Vec<u8>, bool), Value> = BTreeMap::new();
    let mut connected = Vec::new();
    for device in paths(&root, "Devices") {
        let Ok(p) = bus::properties(conn, NM, &device, DEVICE) else {
            continue;
        };
        if !prop::<bool>(&p, "Managed") {
            continue;
        }
        match prop::<u32>(&p, "DeviceType") {
            1 => ethernet.push(json!({"name":prop::<String>(&p,"Interface"),"connected":prop::<u32>(&p,"State")==100})),
            2 => {
                adapters.push(device.to_string());
                if !wifi || !networking { continue; }
                let Ok(w) = bus::properties(conn, NM, &device, WIFI) else { continue; };
                can_create |= prop::<u32>(&w, "WirelessCapabilities") & WIFI_CREATE_CAPABILITIES != 0;
                let access = path(&w, "ActiveAccessPoint");
                for ap in paths(&w, "AccessPoints") {
                    let Ok(ap_info) = bus::properties(conn, NM, &ap, AP) else { continue; };
                    let ssid: Vec<u8> = prop(&ap_info, "Ssid");
                    if ssid.is_empty() { continue; }
                    let secure = prop::<u32>(&ap_info, "Flags") & 1 != 0
                        || prop::<u32>(&ap_info, "WpaFlags") != 0 || prop::<u32>(&ap_info, "RsnFlags") != 0;
                    let strength = prop::<u8>(&ap_info, "Strength");
                    let is_connected = access == ap.as_str() && prop::<u32>(&p,"State")==100;
                    let name = String::from_utf8_lossy(&ssid);
                    let profile = saved.get(&(ssid.clone(), secure));
                    let access_id = format!("{}:{secure}", ssid.iter().map(|byte| format!("{byte:02x}")).collect::<String>());
                    let row_key = if is_connected { format!("{access_id}:{device}") } else { access_id.clone() };
                    let row = json!({"key":row_key,"network":access_id,"name":name,"signal":strength,"secure":secure,
                        "profile":profile,"ap":ap.as_str(),"device":device.as_str(),
                        "active":path(&p,"ActiveConnection")});
                    if is_connected {
                        connected.push(row);
                    } else {
                        let key = (ssid, secure);
                        if networks.get(&key).and_then(|other| other["signal"].as_u64()).is_none_or(|other| u64::from(strength) > other) {
                            networks.insert(key,row);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let available = networks
        .into_values()
        .filter(|row| {
            !connected
                .iter()
                .any(|active| active["network"] == row["network"])
        })
        .collect::<Vec<_>>();
    Ok(
        json!({"available":available,"connected":connected,"networking":networking,"wifi":wifi,
        "hardware":hardware,"canCreate":can_create,"adapters":adapters,"ethernet":ethernet,"vpn":vpn}),
    )
}

fn bluetooth_snapshot(conn: &DBusConnection) -> Result<Value> {
    let reply = bus::call(
        conn,
        BLUEZ,
        "/",
        "org.freedesktop.DBus.ObjectManager",
        "GetManagedObjects",
        None,
    )?;
    let managed = reply
        .child_value(0)
        .get::<Managed>()
        .ok_or("Invalid BlueZ model")?;
    let mut adapters = Vec::new();
    let mut devices = Vec::new();
    for (object, interfaces) in managed {
        if let Some(a) = interfaces.get(ADAPTER) {
            adapters.push(json!({"key":object.as_str(),"powered":a.get("Powered").and_then(Variant::get::<bool>).unwrap_or(false)}));
        }
        if let Some(d) = interfaces.get(BT_DEVICE) {
            let title = d
                .get("Alias")
                .and_then(Variant::str)
                .unwrap_or("Unknown device");
            let connected = d
                .get("Connected")
                .and_then(Variant::get::<bool>)
                .unwrap_or(false);
            let paired = d
                .get("Paired")
                .and_then(Variant::get::<bool>)
                .unwrap_or(false);
            let icon = d.get("Icon").and_then(Variant::str);
            let battery = interfaces
                .get("org.bluez.Battery1")
                .and_then(|p| p.get("Percentage"))
                .and_then(Variant::get::<u8>);
            let adapter = d.get("Adapter").and_then(Variant::str);
            let address = d.get("Address").and_then(Variant::str);
            devices.push(
                json!({"key":object.as_str(),"name":title,"connected":connected,
                "paired":paired,"icon":icon,"battery":battery,"adapter":adapter,"address":address}),
            );
        }
    }
    devices.sort_by(|a, b| {
        a["name"]
            .as_str()
            .cmp(&b["name"].as_str())
            .then(a["key"].as_str().cmp(&b["key"].as_str()))
    });
    Ok(json!({"adapters":adapters,"devices":devices}))
}

fn emit(value: &Value) {
    let mut out = io::stdout().lock();
    let _ = serde_json::to_writer(&mut out, value).and_then(|_| {
        writeln!(out)
            .and_then(|_| out.flush())
            .map_err(serde_json::Error::io)
    });
}

#[derive(Clone, Default)]
struct Model {
    value: RefCell<Value>,
    dirty: Cell<bool>,
    running: Cell<bool>,
    completed: RefCell<Vec<Value>>,
}

fn action_error(error: Box<dyn std::error::Error>) -> String {
    match error.downcast::<glib::Error>() {
        Ok(mut error) => {
            gio::DBusError::strip_remote_error(&mut error);
            error.message().to_owned()
        }
        Err(error) => error.to_string(),
    }
}

struct WifiScan {
    ticket: Ticket,
    waiting: HashSet<String>,
    error: Option<String>,
}

struct Service {
    conn: DBusConnection,
    network: Model,
    bluetooth: Model,
    visible: Cell<bool>,
    network_visible: Cell<bool>,
    scan: RefCell<Option<WifiScan>>,
    discovery_request: Cell<Option<Ticket>>,
    discovery: Cell<bool>,
    busy_discovery: Cell<bool>,
    owned_discovery: RefCell<Vec<String>>,
}

impl Service {
    fn update(self: &Rc<Self>, network: bool) {
        let model = if network {
            &self.network
        } else {
            &self.bluetooth
        };
        model.dirty.set(true);
        if model.running.replace(true) {
            return;
        }
        let service = self.clone();
        glib::MainContext::default().spawn_local(async move {
            let model = if network {
                &service.network
            } else {
                &service.bluetooth
            };
            let kind = if network { "network" } else { "bluetooth" };
            while model.dirty.replace(false) {
                let completed = model.completed.take();
                let conn = service.conn.clone();
                let snapshot = gio::spawn_blocking(move || {
                    if network {
                        wifi_snapshot(&conn)
                    } else {
                        bluetooth_snapshot(&conn)
                    }
                    .ok()
                    .map(|data| popup::prepare(kind, data))
                })
                .await
                .ok()
                .flatten();
                let value = snapshot.unwrap_or(Value::Null);
                if *model.value.borrow() != value
                    || !completed.is_empty()
                    || model.value.borrow().is_null()
                {
                    emit(&json!({"kind":kind,"data":value,"completed":completed}));
                    model.value.replace(value);
                }
            }
            model.running.set(false);
        });
    }

    // RequestScan only acknowledges the request. LastScan changes separately
    // on each radio, and may arrive before its method reply.
    fn scan(self: &Rc<Self>, ticket: Ticket) {
        let id = ticket.id;
        if self.scan.borrow().is_some() {
            return;
        }
        let adapters: Vec<_> = self.network.value.borrow()["adapters"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        if adapters.is_empty() {
            emit(&json!({"completed":[ticket.finish(Some("No Wi-Fi adapter available.".into()))]}));
            return;
        }
        self.scan.replace(Some(WifiScan {
            ticket,
            waiting: adapters.iter().cloned().collect(),
            error: None,
        }));
        for adapter in adapters {
            let service = self.clone();
            glib::MainContext::default().spawn_local(async move {
                let args = (HashMap::<String, Variant>::new(),).to_variant();
                if let Err(error) =
                    invoke(&service.conn, NM, &adapter, WIFI, "RequestScan", Some(args)).await
                    && service
                        .scan
                        .borrow()
                        .as_ref()
                        .is_some_and(|scan| scan.ticket.id == id)
                {
                    service.finish_scan(Some(&adapter), Some(action_error(error)));
                }
            });
        }
    }

    // A radio disappearing ends its part of the scan. A service or power
    // loss cancels the entire request, including any outstanding replies.
    fn finish_scan(&self, adapter: Option<&str>, error: Option<String>) {
        let mut current = self.scan.borrow_mut();
        let Some(scan) = current.as_mut() else { return };
        if let Some(adapter) = adapter {
            if !scan.waiting.remove(adapter) {
                return;
            }
            if error.is_some() {
                scan.error = error;
            }
            if !scan.waiting.is_empty() {
                return;
            }
        }
        if let Some(scan) = current.take() {
            emit(&json!({"completed":[scan.ticket.finish(scan.error)]}));
        }
    }

    fn discovery_ended(&self, adapter: &str) {
        let mut owned = self.owned_discovery.borrow_mut();
        if let Some(index) = owned.iter().position(|path| path == adapter) {
            owned.swap_remove(index);
            if owned.is_empty() && !self.busy_discovery.get() {
                self.discovery.set(false);
                emit(&json!({"discovering":false}));
            }
        }
    }

    fn discovery(self: &Rc<Self>) {
        if self.busy_discovery.replace(true) {
            return;
        }
        let service = self.clone();
        glib::MainContext::default().spawn_local(async move {
            let mut error = None;
            loop {
                let desired = service.discovery.get() && service.visible.get();
                if desired == !service.owned_discovery.borrow().is_empty() {
                    break;
                }
                if desired {
                    let adapters: Vec<_> = service.bluetooth.value.borrow()["adapters"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|row| row["powered"] == true)
                        .filter_map(|row| row["key"].as_str().map(str::to_owned))
                        .collect();
                    for adapter in adapters {
                        if invoke(
                            &service.conn,
                            BLUEZ,
                            &adapter,
                            ADAPTER,
                            "StartDiscovery",
                            None,
                        )
                        .await
                        .is_ok()
                        {
                            service.owned_discovery.borrow_mut().push(adapter);
                        }
                    }
                    if service.owned_discovery.borrow().is_empty() {
                        service.discovery.set(false);
                        error = Some("Bluetooth discovery could not start.".into());
                    }
                } else {
                    let adapters = service.owned_discovery.take();
                    for adapter in adapters {
                        let _ = invoke(
                            &service.conn,
                            BLUEZ,
                            &adapter,
                            ADAPTER,
                            "StopDiscovery",
                            None,
                        )
                        .await;
                    }
                }
            }
            let completed = service.discovery_request.take().map(|ticket| [ticket.finish(error)]);
            emit(&json!({"discovering":!service.owned_discovery.borrow().is_empty(),"completed":completed}));
            service.busy_discovery.set(false);
        });
    }

    fn request(self: &Rc<Self>, req: Request) {
        match req.action.as_str() {
            "visible" => {
                if req.kind == "network" {
                    self.network_visible.set(req.enabled);
                    if req.enabled {
                        self.update(true);
                    }
                } else {
                    self.visible.set(req.enabled);
                    if req.enabled {
                        self.update(false);
                    } else {
                        self.discovery.set(false);
                        self.discovery();
                    }
                }
                return;
            }
            "scan" if req.kind == "network" => {
                self.scan(req.ticket(&self.network.value.borrow()));
                return;
            }
            "discover" => {
                self.discovery_request
                    .set(Some(req.ticket(&self.bluetooth.value.borrow())));
                self.discovery.set(req.enabled);
                self.discovery();
                return;
            }
            "refresh" => {
                self.update(true);
                self.update(false);
                return;
            }
            _ => {}
        }
        let service = self.clone();
        glib::MainContext::default().spawn_local(async move {
            let network = req.kind == "network";
            let model = if network {
                &service.network
            } else {
                &service.bluetooth
            };
            let state = model.value.borrow().clone();
            let ticket = req.ticket(&state);
            let result = perform(&service.conn, &state, &req).await;
            if result.is_ok() && req.action == "power" && !req.enabled {
                service.discovery.set(false);
                service.discovery();
            }
            let error = result.err().map(action_error);
            model.completed.borrow_mut().push(ticket.finish(error));
            service.update(network);
        });
    }
}

async fn invoke(
    conn: &DBusConnection,
    name: &str,
    path: &str,
    iface: &str,
    method: &str,
    args: Option<Variant>,
) -> Result<Variant> {
    Ok(conn
        .call_future(
            Some(name),
            path,
            iface,
            method,
            args.as_ref(),
            None,
            gio::DBusCallFlags::NONE,
            90_000,
        )
        .await?)
}

fn obj(value: &str) -> Result<ObjectPath> {
    Ok(ObjectPath::try_from(value)?)
}
fn field<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .ok_or_else(|| "The selected item is no longer available.".into())
}
fn item<'a>(state: &'a Value, list: &str, key: &str) -> Result<&'a Value> {
    state[list]
        .as_array()
        .into_iter()
        .flatten()
        .find(|row| row["key"] == key)
        .ok_or_else(|| "The selected item is no longer available.".into())
}

async fn perform(conn: &DBusConnection, state: &Value, req: &Request) -> Result<()> {
    let action = req.action.as_str();
    if req.kind == "network" {
        match action {
            "networking" => {
                invoke(
                    conn,
                    NM,
                    NM_ROOT,
                    NM,
                    "Enable",
                    Some((req.enabled,).to_variant()),
                )
                .await?;
            }
            "wifi" => {
                invoke(
                    conn,
                    NM,
                    NM_ROOT,
                    PROPERTIES,
                    "Set",
                    Some((NM, "WirelessEnabled", req.enabled.to_variant()).to_variant()),
                )
                .await?;
            }
            "connect" => {
                let row = item(state, "available", &req.key)?;
                let ap = obj(field(row, "ap")?)?;
                let device = obj(field(row, "device")?)?;
                if let Some(profile) = row["profile"].as_str() {
                    invoke(
                        conn,
                        NM,
                        NM_ROOT,
                        NM,
                        "ActivateConnection",
                        Some((obj(profile)?, device, ap).to_variant()),
                    )
                    .await?;
                } else if row["secure"] == true
                    && applet_action("ssid", field(row, "name")?).await.is_ok()
                {
                    // Let nm-applet configure and collect credentials for a new secured profile.
                } else {
                    invoke(
                        conn,
                        NM,
                        NM_ROOT,
                        NM,
                        "AddAndActivateConnection",
                        Some((Settings::new(), device, ap).to_variant()),
                    )
                    .await?;
                }
            }
            "disconnect" | "vpn" => {
                let row = item(
                    state,
                    if action == "vpn" { "vpn" } else { "connected" },
                    &req.key,
                )?;
                if let Some(active) = row["active"]
                    .as_str()
                    .filter(|path| !path.is_empty() && *path != "/")
                {
                    invoke(
                        conn,
                        NM,
                        NM_ROOT,
                        NM,
                        "DeactivateConnection",
                        Some((obj(active)?,).to_variant()),
                    )
                    .await?;
                } else if action == "vpn" {
                    invoke(
                        conn,
                        NM,
                        NM_ROOT,
                        NM,
                        "ActivateConnection",
                        Some((obj(&req.key)?, obj("/")?, obj("/")?).to_variant()),
                    )
                    .await?;
                }
            }
            "hidden" | "create" | "information" => applet_action(action, "").await?,
            _ => return fail("Unknown network operation."),
        }
    } else if req.kind == "bluetooth" {
        if action == "power" {
            for adapter in state["adapters"].as_array().into_iter().flatten() {
                invoke(
                    conn,
                    BLUEZ,
                    field(adapter, "key")?,
                    PROPERTIES,
                    "Set",
                    Some((ADAPTER, "Powered", req.enabled.to_variant()).to_variant()),
                )
                .await?;
            }
        } else {
            let row = item(state, "devices", &req.key)?;
            let device = field(row, "key")?;
            match action {
                "pair" => {
                    invoke(conn, BLUEZ, device, BT_DEVICE, "Pair", None).await?;
                }
                "connect" => {
                    invoke(conn, BLUEZ, device, BT_DEVICE, "Connect", None).await?;
                }
                "disconnect" => {
                    invoke(conn, BLUEZ, device, BT_DEVICE, "Disconnect", None).await?;
                }
                "forget" => {
                    invoke(
                        conn,
                        BLUEZ,
                        field(row, "adapter")?,
                        ADAPTER,
                        "RemoveDevice",
                        Some((obj(device)?,).to_variant()),
                    )
                    .await?;
                }
                _ => return fail("Unknown Bluetooth operation."),
            }
        }
    } else {
        return fail("Unknown connectivity device.");
    }
    Ok(())
}

const APPLET: &str = "org.freedesktop.network-manager-applet";
const APPLET_MENU: &str = "/org/ayatana/NotificationItem/nm_applet/Menu";
const MENU_IFACE: &str = "com.canonical.dbusmenu";

async fn applet_action(action: &str, ssid: &str) -> Result<()> {
    let conn = gio::bus_get_future(gio::BusType::Session).await?;
    let about = |id| {
        invoke(
            &conn,
            APPLET,
            APPLET_MENU,
            MENU_IFACE,
            "AboutToShow",
            Some((id,).to_variant()),
        )
    };
    let root_id = 0i32;
    let _ = about(root_id).await;
    let reply = invoke(
        &conn,
        APPLET,
        APPLET_MENU,
        MENU_IFACE,
        "GetLayout",
        Some((root_id, 2i32, vec!["label", "enabled"]).to_variant()),
    )
    .await?;
    let root = reply.child_value(1);
    let id = if action == "ssid" {
        let submenu =
            menu_item(&root, "available", "").ok_or("No applet Wi-Fi submenu is available.")?;
        let _ = about(submenu).await;
        let reply = invoke(
            &conn,
            APPLET,
            APPLET_MENU,
            MENU_IFACE,
            "GetLayout",
            Some((submenu, 2i32, vec!["label", "enabled"]).to_variant()),
        )
        .await?;
        menu_item(&reply.child_value(1), action, ssid)
    } else {
        menu_item(&root, action, ssid)
    }
    .ok_or("The NetworkManager applet action is unavailable.")?;
    invoke(
        &conn,
        APPLET,
        APPLET_MENU,
        MENU_IFACE,
        "Event",
        Some((id, "clicked", 0i32.to_variant(), 0u32).to_variant()),
    )
    .await?;
    Ok(())
}

fn menu_item(row: &Variant, action: &str, ssid: &str) -> Option<i32> {
    let fields = VariantDict::new(Some(&row.child_value(1)));
    let label: String = prop(&fields, "label");
    let normalized = label
        .replace('_', "")
        .trim_end_matches(['…', '.'])
        .to_ascii_lowercase();
    let matches = match action {
        "hidden" => normalized == "connect to hidden wi-fi network",
        "create" => normalized == "create new wi-fi network",
        "information" => normalized == "connection information",
        "available" => normalized == "available networks",
        "ssid" => label == ssid || label.replace("__", "_") == ssid,
        _ => false,
    };
    if matches
        && fields
            .lookup::<bool>("enabled")
            .ok()
            .flatten()
            .unwrap_or(true)
    {
        return row.child_value(0).get();
    }
    row.child_value(2)
        .iter()
        .filter_map(|child| child.as_variant())
        .find_map(|child| menu_item(&child, action, ssid))
}

pub fn serve() -> Result<()> {
    let conn = bus::connect(gio::BusType::System)?;
    let service = Rc::new(Service {
        conn: conn.clone(),
        network: Model::default(),
        bluetooth: Model::default(),
        visible: Cell::new(false),
        network_visible: Cell::new(false),
        scan: RefCell::default(),
        discovery_request: Cell::default(),
        discovery: Cell::new(false),
        busy_discovery: Cell::new(false),
        owned_discovery: RefCell::default(),
    });
    let mut listeners = Vec::new();
    for (name, network) in [(NM, true), (BLUEZ, false)] {
        let service = service.clone();
        listeners.push(conn.subscribe_to_signal(
            Some(name),
            None,
            None,
            None,
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                let relevant = match signal.signal_name {
                    "PropertiesChanged" => {
                        let iface = signal.parameters.child_value(0);
                        let props = signal.parameters.child_value(1);
                        let props = VariantDict::new(Some(&props));
                        let turned_off = |key: &str| props.lookup::<bool>(key) == Ok(Some(false));
                        match iface.str() {
                            Some(WIFI) if props.contains("LastScan") => {
                                service.finish_scan(Some(signal.object_path), None);
                            }
                            Some(NM)
                                if [
                                    "WirelessEnabled",
                                    "NetworkingEnabled",
                                    "WirelessHardwareEnabled",
                                ]
                                .into_iter()
                                .any(turned_off) =>
                            {
                                service.finish_scan(None, None)
                            }
                            Some(DEVICE)
                                if turned_off("Managed")
                                    || prop::<u32>(&props, "State") == DEVICE_STATE_UNAVAILABLE =>
                            {
                                service.finish_scan(Some(signal.object_path), None);
                            }
                            Some(ADAPTER) if turned_off("Powered") || turned_off("Discovering") => {
                                service.discovery_ended(signal.object_path);
                            }
                            _ => {}
                        }
                        let fields: &[&str] = match iface.str() {
                            Some(NM) => &[
                                "NetworkingEnabled",
                                "WirelessEnabled",
                                "WirelessHardwareEnabled",
                                "ActiveConnections",
                                "Devices",
                            ],
                            Some(DEVICE) => &["State", "Managed", "ActiveConnection"],
                            Some(WIFI) => &["AccessPoints", "ActiveAccessPoint", "LastScan"],
                            Some(AP) if service.network_visible.get() => {
                                &["Strength", "Flags", "WpaFlags", "RsnFlags", "Ssid"]
                            }
                            Some(ACTIVE) => &["State"],
                            Some(ADAPTER) => &["Powered"],
                            Some(BT_DEVICE) => &["Alias", "Icon", "Connected", "Paired"],
                            Some("org.bluez.Battery1") => &["Percentage"],
                            _ => &[],
                        };
                        fields.iter().any(|key| props.contains(key))
                    }
                    "DeviceRemoved" => {
                        if let Some(path) = signal.parameters.child_value(0).str() {
                            service.finish_scan(Some(path), None);
                        }
                        true
                    }
                    "InterfacesRemoved" => {
                        if !network
                            && let Some((path, interfaces)) =
                                signal.parameters.get::<(ObjectPath, Vec<String>)>()
                            && interfaces.iter().any(|iface| iface == ADAPTER)
                        {
                            service.discovery_ended(&path);
                        }
                        true
                    }
                    "InterfacesAdded" | "DeviceAdded" | "AccessPointAdded"
                    | "AccessPointRemoved" | "NewConnection" | "ConnectionRemoved" | "Updated"
                    | "Removed" => true,
                    _ => false,
                };
                if relevant {
                    service.update(network);
                }
            },
        ));
    }
    let _owners = bus::watch_owners(&conn, {
        let service = service.clone();
        move |name| match name {
            NM => {
                service.finish_scan(None, None);
                service.update(true);
            }
            BLUEZ => {
                service.owned_discovery.take();
                service.discovery.set(false);
                service.discovery();
                service.update(false);
            }
            _ => (),
        }
    });
    service.update(true);
    service.update(false);
    let input = gio::DataInputStream::new(&gio::UnixInputStream::take_fd(
        io::stdin().as_fd().try_clone_to_owned()?,
    ));
    glib::MainContext::default().block_on(async {
        while let Ok(line) = input.read_line_future(glib::Priority::DEFAULT).await {
            let Some(line) = line else {
                break;
            };
            if let Ok(request) = serde_json::from_slice::<Request>(&line) {
                service.request(request);
            }
        }
    });
    Ok(())
}

/// Preserve the applets' icon state while Waybar uses an Arch-owned click target.
fn indicator(kind: &str) -> Result<()> {
    let (name, path, fallback, icons): (&str, &str, &str, &[&str]) = if kind == "network" {
        (
            APPLET,
            "/org/ayatana/NotificationItem/nm_applet",
            "nm-no-connection",
            &[
                "nm-no-connection",
                "nm-device-wired",
                "nm-device-wwan",
                "nm-signal-0",
                "nm-signal-25",
                "nm-signal-50",
                "nm-signal-75",
                "nm-signal-100",
            ],
        )
    } else {
        (
            "org.blueman.Tray",
            "/org/blueman/sni",
            "blueman-disabled",
            &["blueman-tray", "blueman-disabled", "blueman-active"],
        )
    };
    let conn = bus::connect(gio::BusType::Session)?;
    let previous = Rc::new(RefCell::new(String::new()));
    let snapshot = {
        let conn = conn.clone();
        let previous = previous.clone();
        move || {
            let icon = bus::properties(&conn, name, path, "org.kde.StatusNotifierItem")
                .ok()
                .map(|p| prop::<String>(&p, "IconName"))
                .unwrap_or_default();
            let class = icon
                .trim_end_matches("-symbolic")
                .trim_end_matches("-secure");
            let class = if icons.contains(&class) {
                class
            } else {
                fallback
            };
            if previous.borrow().as_str() != class {
                previous.replace(class.into());
                // Network icons are CSS images. Bluetooth uses the same Lucide
                // font as the other Waybar controls, independent of icon theme.
                let text = match class {
                    "blueman-disabled" => crate::icons::glyph("bluetooth-off"),
                    "blueman-tray" | "blueman-active" => crate::icons::glyph("bluetooth"),
                    _ => "\u{00a0}",
                };
                emit(&json!({"text":text,"class":class}));
            }
        }
    };
    let _changes = conn.subscribe_to_signal(
        Some(name),
        None,
        None,
        Some(path),
        None,
        gio::DBusSignalFlags::NONE,
        {
            let snapshot = snapshot.clone();
            move |_| snapshot()
        },
    );
    let _owners = bus::watch_owners(&conn, {
        let snapshot = snapshot.clone();
        move |owner| {
            if owner == name {
                snapshot();
            }
        }
    });
    snapshot();
    glib::MainLoop::new(None, false).run();
    Ok(())
}
