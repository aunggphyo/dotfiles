mod tray;
use super::*;
use std::sync::{Arc, Mutex};
const XML: &str = r#"<node><interface name="org.arch.NotificationTest">
      <method name="Configure"><arg type="s" direction="in"/></method><method name="State"><arg type="s" direction="out"/></method>
    </interface><interface name="org.kde.StatusNotifierWatcher"><property name="RegisteredStatusNotifierItems" type="as" access="read"/></interface>
    <interface name="org.kde.StatusNotifierItem"><property name="Id" type="s" access="read"/><method name="Activate"><arg type="i" direction="in"/><arg type="i" direction="in"/></method></interface>
    <interface name="org.freedesktop.Application"><method name="Activate"><arg type="a{sv}" direction="in"/></method></interface></node>"#;
const APP: &str = "org.example.NotificationFixture";
const TEST: &str = "org.arch.NotificationTest";
const TRAY: &str = "org.kde.StatusNotifierWatcher";
type State = Arc<Mutex<Value>>;
type Listeners = Arc<Mutex<Vec<UnixStream>>>;
fn client(address: &str, class: &str, history: u32) -> Value {
    json!({
        "address":address, "class":class, "initialClass":class, "pid":999999,
        "mapped":true, "hidden":false, "floating":false, "focusHistoryID":history,
        "size":[640,480], "workspace":{"id":2,"name":"2"}
    })
}
fn open_window(state: &State, listeners: &Listeners, launch: bool) {
    let mut data = state.lock().unwrap();
    data["clients"] = json!([client(
        "0xabc",
        if launch {
            "org.example.LaunchFixture"
        } else {
            APP
        },
        0
    )]);
    data["clients"][0]["pid"] = json!(std::process::id());
    if launch {
        data["launches"] = json!(data["launches"].as_u64().unwrap() + 1);
    }
    listeners
        .lock()
        .unwrap()
        .retain_mut(|s| writeln!(s, "openwindow>>abc,7,{APP},Fixture").is_ok());
}
fn server(path: PathBuf, handler: impl Fn(UnixStream) + Send + 'static) {
    let socket = UnixListener::bind(path).unwrap();
    thread::spawn(move || {
        for stream in socket.incoming() {
            handler(stream.unwrap());
        }
    });
}
fn hyprland(dir: &Path, state: State, listeners: Listeners) {
    server(dir.join(".socket2.sock"), move |s| {
        listeners.lock().unwrap().push(s)
    });
    server(dir.join(".socket.sock"), move |mut s| {
        let mut cmd = String::new();
        s.read_to_string(&mut cmd).unwrap();
        let mut data = state.lock().unwrap();
        data["calls"].as_array_mut().unwrap().push(json!(cmd));
        let reply = match cmd.as_str() {
            "j/clients" => data["clients"].to_string(),
            "j/monitors" => json!([{
                "focused":false, "scale":1.0, "activeWorkspace":{"id":1}
            }, {
                "focused":true, "scale":1.5, "width":1200.0, "height":1920.0,
                "transform":1, "x":-1280.0, "y":100.0, "reserved":[10.0,40.0,20.0,5.0],
                "activeWorkspace":{"id":7}
            }])
            .to_string(),
            s if s.starts_with("j/") => "{}".into(),
            _ => "ok".into(),
        };
        let _ = s.write_all(reply.as_bytes());
    });
}
fn configure(bus: &gio::DBusConnection, state: &State, case: &str) {
    let mut data = state.lock().unwrap();
    if data["case"] == "dbus" {
        bus_name(bus, APP, false);
    }
    if case == "dbus" {
        bus_name(bus, APP, true);
    }
    let mut clients = match case {
        "current" | "other" => vec![client("0xabc", APP, 0)],
        "multiple" => vec![
            client("0x111", APP, 3),
            client("0x222", APP, 1),
            client("0x333", "org.example.Unrelated", 0),
        ],
        _ => vec![],
    };
    if case == "current" {
        clients[0]["workspace"] = json!({"id":7,"name":"7"});
    }
    *data = json!({"case":case,"clients":clients,"calls":[],"activations":0,"launches":0});
}
fn register(bus: &gio::DBusConnection, state: &State, listeners: &Listeners) {
    for name in [TEST, TRAY] {
        bus_name(bus, name, true);
    }
    let node = gio::DBusNodeInfo::for_xml(XML).unwrap();
    for (iface, path) in [
        (TEST, "/test"),
        (TRAY, "/StatusNotifierWatcher"),
        ("org.kde.StatusNotifierItem", "/StatusNotifierItem"),
        (
            "org.freedesktop.Application",
            "/org/example/NotificationFixture",
        ),
    ] {
        let props = state.clone();
        let state = state.clone();
        let listeners = listeners.clone();
        bus.register_object(path, &node.lookup_interface(iface).unwrap())
            .method_call(move |bus, _, _, _, method, args, inv| {
                match method {
                    "Configure" => configure(&bus, &state, &args.child_get::<String>(0)),
                    "State" => {
                        inv.return_value(Some(&(state.lock().unwrap().to_string(),).to_variant()));
                        return;
                    }
                    "Activate" => {
                        let mut data = state.lock().unwrap();
                        data["activations"] = json!(data["activations"].as_u64().unwrap() + 1);
                        if data["case"] != "unsupported" {
                            let state = state.clone();
                            let listeners = listeners.clone();
                            glib::timeout_add_local_once(
                                Duration::from_millis(if data["case"] == "rapid" { 60 } else { 1 }),
                                move || open_window(&state, &listeners, false),
                            );
                        }
                    }
                    _ => unreachable!(),
                }
                inv.return_value(None);
            })
            .property(move |_, _, _, _, key| {
                if key == "Id" {
                    return APP.to_variant();
                }
                let data = props.lock().unwrap();
                let items = if matches!(
                    data["case"].as_str(),
                    Some("tray" | "rapid" | "unsupported")
                ) {
                    vec!["org.arch.NotificationTest/StatusNotifierItem"]
                } else {
                    vec![]
                };
                items.to_variant()
            })
            .build()
            .unwrap();
    }
}
fn fixtures(root: &Path) {
    let config = root.join("config");
    let apps = root.join("data/applications");
    let sounds = root.join(".local/share/sounds/freedesktop/stereo");
    for dir in [
        &apps,
        &sounds,
        &root.join("bin"),
        &root.join("run/hypr/fixture"),
    ] {
        fs::create_dir_all(dir).unwrap();
    }
    icons_at(&config);
    for item in ["arch/notifications", "hypr"] {
        symlink(
            Path::new(ROOT).join(".config").join(item),
            config.join(item),
        )
        .unwrap();
    }
    let exe = root.join("arch-notification-fixture-app");
    script(&exe, r#": > "$HOME/launched""#);
    for (name, dbus) in [("NotificationFixture", true), ("LaunchFixture", false)] {
        fs::write(apps.join(format!("org.example.{name}.desktop")),format!("[Desktop Entry]\nType=Application\nName=Notification Fixture\nExec={}\nStartupWMClass=org.example.{name}\nDBusActivatable={dbus}\n",exe.display())).unwrap();
    }
    let opener = root.join("fixture-opener");
    script(&opener, r#"printf '%s\n' "$1" >> "$HOME/opened-uri""#);
    fs::write(apps.join("org.example.FileOpener.desktop"),format!("[Desktop Entry]\nType=Application\nName=Fixture file opener\nExec={} %u\nMimeType=image/png;inode/directory;text/plain;\n",opener.display())).unwrap();
    let mime = "image/png=org.example.FileOpener.desktop;\ninode/directory=org.example.FileOpener.desktop;\ntext/plain=org.example.FileOpener.desktop;\n";
    fs::write(apps.join("mimeinfo.cache"), format!("[MIME Cache]\n{mime}")).unwrap();
    fs::write(
        config.join("mimeapps.list"),
        format!("[Default Applications]\n{mime}"),
    )
    .unwrap();
    fs::write(sounds.join("screen-capture.oga"), "fixture").unwrap();
    script(
        &root.join("bin/paplay"),
        r#"printf played >> "$HOME/sound-played""#,
    );
}
#[test]
#[ignore = "Wayland and private session bus"]
fn protocol_fixture() {
    private_session("notifications::protocol_fixture", 120, scenario);
}
fn scenario(root: &Path) {
    fixtures(root);
    let state = Arc::new(Mutex::new(
        json!({"case":"","clients":[],"calls":[],"launches":0,"activations":0}),
    ));
    let listeners = Listeners::default();
    hyprland(
        &root.join("run/hypr/fixture"),
        state.clone(),
        listeners.clone(),
    );
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).unwrap();
    register(&bus, &state, &listeners);
    let mut child = Process(
        Command::new(env!("CARGO"))
            .args([
                "test",
                "--bin",
                "arch",
                "notification_protocol_fixture",
                "--",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("HYPRLAND_INSTANCE_SIGNATURE", "fixture")
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("XDG_DATA_HOME", root.join("data"))
            .env("XDG_DATA_DIRS", root.join("data"))
            .env(
                "PATH",
                format!("{}/bin:{}", root.display(), env::var("PATH").unwrap()),
            )
            .env("ARCH_NOTIFICATION_FIXTURE", "1")
            .env("ARCH_NOTIFICATION_FIXTURE_ROOT", root)
            .spawn()
            .unwrap(),
    );
    let ctx = glib::MainContext::default();
    loop {
        while ctx.iteration(false) {}
        if fs::remove_file(root.join("launched")).is_ok() {
            open_window(&state, &listeners, true);
        }
        if let Some(status) = child.0.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        sleep(2);
    }
}
