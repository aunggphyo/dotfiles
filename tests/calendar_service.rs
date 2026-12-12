use super::*;
use chrono::{Local, Utc};
use std::{cell::RefCell, rc::Rc};

#[test]
#[ignore = "private D-Bus session, GNOME keyring and secret-tool"]
fn calendar_service() {
    private_session("calendar_service::calendar_service", 45, scenario);
}
fn cli(args: &[&str]) -> String {
    run(Command::new("timeout")
        .args(["5", ARCH, "calendar"])
        .args(args))
    .trim()
    .to_owned()
}
fn start() -> Process {
    let mut p = Process(
        Command::new(ARCH)
            .args(["calendar", "--service"])
            .spawn()
            .unwrap(),
    );
    sleep(300);
    assert!(p.0.try_wait().unwrap().is_none());
    p
}
fn wait_status(expected: &str) {
    let ctx = glib::MainContext::default();
    for _ in 0..100 {
        while ctx.iteration(false) {}
        let status = thread::spawn(|| cli(&["status"]));
        while !status.is_finished() {
            while ctx.iteration(false) {}
            sleep(5);
        }
        if status.join().unwrap() == expected {
            return;
        }
        sleep(100);
    }
    panic!("expected {expected}, got {}", cli(&["status"]));
}
fn scenario(root: &Path) {
    let mut keyring = Process(
        Command::new("gnome-keyring-daemon")
            .args(["--foreground", "--unlock", "--components=secrets"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    keyring
        .0
        .stdin
        .take()
        .unwrap()
        .write_all(b"fixture")
        .unwrap();
    sleep(600);
    let config = root.join(".config/arch/calendar");
    let cache = root.join(".cache/arch/calendar");
    fs::create_dir_all(&config).unwrap();
    fs::set_permissions(&config, fs::Permissions::from_mode(0o700)).unwrap();
    let client = root.join("client.json");
    let local = config.join("credentials.json");
    fs::write(&client,json!({"installed":{"client_id":"fixture.apps.googleusercontent.com","client_secret":"fixture"}}).to_string()).unwrap();
    fs::write(&local, r#"{"web":{}}"#).unwrap();
    let service = start();
    assert_eq!(cli(&["status"]), "Not configured");
    fs::remove_file(&local).unwrap();
    assert_eq!(cli(&["status"]), "Not connected");
    fs::rename(client, &local).unwrap();
    fs::set_permissions(&local, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(cli(&["status"]), "Not connected");
    assert_eq!(parse(&cli(&["settings"]))["preferences"]["interval"], 5);
    drop(service);
    let day = Local::now().date_naive();
    let tomorrow = day.succ_opt().unwrap().to_string();
    fs::write(config.join("connected"), "true").unwrap();
    let attrs = ["application", "arch", "service", "google-calendar"];
    let mut secret = Command::new("timeout")
        .args(["4", "secret-tool", "store", "--label=Fixture"])
        .args(attrs)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    secret.stdin.take().unwrap().write_all(b"fixture").unwrap();
    assert!(secret.wait().unwrap().success());
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).unwrap();
    bus_name(&bus, "org.freedesktop.Notifications", true);
    let node = gio::DBusNodeInfo::for_xml(
        r#"<node><interface name="org.freedesktop.Notifications"><method name="Notify">
          <arg type="s"/><arg type="u"/><arg type="s"/><arg type="s"/><arg type="s"/>
          <arg type="as"/><arg type="a{sv}"/><arg type="i"/><arg type="u" direction="out"/>
        </method></interface></node>"#,
    )
    .unwrap();
    let received = Rc::new(RefCell::new(Vec::new()));
    let messages = received.clone();
    bus.register_object("/org/freedesktop/Notifications", &node.interfaces()[0])
        .method_call(move |_, _, _, _, _, args, inv| {
            messages.borrow_mut().push(args);
            inv.return_value(Some(&(1u32,).to_variant()));
        })
        .build()
        .unwrap();
    let now = Utc::now();
    let data = json!({
        "first":day.to_string(), "last":tomorrow,
        "calendars":[{"primary":true,"id":"me","summary":"Fixture"}],
        "data":{"me":{"events":{
            "fixture":{
                "summary":"Fixture", "start":{"date":day.to_string()}, "end":{"date":tomorrow}
            },
            "alarm":{
                "summary":"Reminder", "start":{"dateTime":now.to_rfc3339()},
                "end":{"dateTime":(now+chrono::Duration::minutes(5)).to_rfc3339()},
                "reminders":{"overrides":[{"method":"popup","minutes":0}]}
            }
        }}}
    });
    fs::write(cache.join("events.json"), data.to_string()).unwrap();
    let prefs = config.join("preferences.json");
    fs::write(
        &prefs,
        json!({"personal":true,"reminders":true,"interval":5}).to_string(),
    )
    .unwrap();
    let service = start();
    wait_status("Offline");
    assert_eq!(received.borrow().len(), 1);
    let msg = received.borrow()[0].clone();
    assert_eq!(msg.child_get::<String>(3), "Reminder");
    assert_eq!(
        glib::VariantDict::new(Some(&msg.child_value(6)))
            .lookup::<bool>("transient")
            .unwrap(),
        Some(true)
    );
    assert!(cache.join("notified.json").exists());
    drop(service);
    let _service = start();
    assert_eq!(parse(&cli(&["today"]))[0]["title"], "Fixture");
    assert_eq!(parse(&cli(&["list"])).as_array().unwrap().len(), 1);
    wait_status("Offline");
    assert_eq!(parse(&cli(&["today"]))[0]["title"], "Fixture");
    assert_eq!(received.borrow().len(), 1);
    let mut socket = UnixStream::connect(root.join("run/arch-calendar/service.sock")).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut lines = BufReader::new(socket.try_clone().unwrap()).lines();
    writeln!(socket, "watch").unwrap();
    assert_eq!(parse(&lines.next().unwrap().unwrap())["connected"], true);
    writeln!(
        socket,
        "{}",
        json!({"op":"set","key":"personal","value":false})
    )
    .unwrap();
    assert_eq!(parse(&lines.next().unwrap().unwrap())["days"], json!({}));
    assert_eq!(
        fs::metadata(prefs).unwrap().permissions().mode() & 0o777,
        0o600
    );
    drop(lines);
    drop(socket);
    assert_eq!(cli(&["logout", "--confirm"]), "Disconnecting…");
    wait_status("Not connected");
    assert!(local.exists());
    assert_eq!(fs::read_dir(config).unwrap().count(), 1);
    assert_eq!(fs::read_dir(cache).unwrap().count(), 0);
    assert_eq!(
        Command::new("timeout")
            .args(["3", "secret-tool", "lookup"])
            .args(attrs)
            .stdout(Stdio::null())
            .status()
            .unwrap()
            .code(),
        Some(1)
    );
}
