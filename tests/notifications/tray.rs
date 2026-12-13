// Exercise the actual Waybar GIO filter and Rust status client on a private bus.
use super::*;
use gio::prelude::ObjectType;
use std::{
    ffi::{CStr, c_char, c_int, c_uint},
    ptr::null_mut,
};
#[path = "../../src/waybar/native/gtk3.rs"]
mod gtk3;
use gtk3::{Ptr, g_object_unref};
#[path = "../../src/waybar/native/tray.rs"]
mod bridge;

#[test]
#[ignore = "private session bus and Hyprland IPC fixture"]
fn tray_activation() {
    private_session("notifications::tray::tray_activation", 25, scenario);
}

fn scenario(root: &Path) {
    fixtures(root);
    let state = Arc::new(Mutex::new(json!({})));
    let listeners = Listeners::default();
    hyprland(
        &root.join("run/hypr/fixture"),
        state.clone(),
        listeners.clone(),
    );
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).unwrap();
    register(&bus, &state, &listeners);
    bus_name(
        &bus,
        &format!("org.arch.Waybar.Tooltips.p{}", std::process::id()),
        true,
    );
    let _host = Process(
        Command::new(ARCH)
            .args(["notify-client", "-swb"])
            .env("HYPRLAND_INSTANCE_SIGNATURE", "fixture")
            .env("XDG_DATA_HOME", root.join("data"))
            .spawn()
            .unwrap(),
    );
    // SAFETY: the private session and its shared connection outlive this test.
    unsafe { bridge::install(bus.as_ptr() as Ptr) };
    let ctx = glib::MainContext::default();
    let wait = |predicate: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !predicate() {
            while ctx.iteration(false) {}
            assert!(
                start.elapsed() < Duration::from_secs(3),
                "{}",
                state.lock().unwrap()
            );
            sleep(1);
        }
    };
    wait(&|| bridge::ready());
    // Another item with a non-default path, as used by indicator hosts.
    let api = gio::DBusNodeInfo::for_xml(r#"<node><interface name="org.freedesktop.StatusNotifierItem">
        <method name="Activate"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
        <method name="SecondaryActivate"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
        <method name="ContextMenu"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
    </interface></node>"#).unwrap();
    let iface = "org.freedesktop.StatusNotifierItem";
    let path = "/org/example/Indicator";
    let calls = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let observed = calls.clone();
    bus.register_object(path, &api.lookup_interface(iface).unwrap())
        .method_call(move |_, _, _, _, method, args, inv| {
            observed
                .borrow_mut()
                .push((method.to_owned(), args.get::<(i32, i32)>().unwrap()));
            inv.return_value(None);
        })
        .build()
        .unwrap();
    let click = |method: &str| {
        bus.call(
            Some(TEST),
            path,
            iface,
            method,
            Some(&(37i32, 45i32).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            1000,
            gio::Cancellable::NONE,
            |r| {
                r.unwrap();
            },
        );
    };
    click("SecondaryActivate");
    click("ContextMenu");
    wait(&|| calls.borrow().len() == 2);
    assert_eq!(
        *calls.borrow(),
        [
            ("SecondaryActivate".into(), (37, 45)),
            ("ContextMenu".into(), (37, 45))
        ]
    );
    for case in [
        "current", "floating", "other", "multiple", "hidden", "rapid", "tray",
    ] {
        configure(&bus, &state, case);
        {
            let mut data = state.lock().unwrap();
            if matches!(case, "floating" | "hidden") {
                data["clients"] = json!([client("0xabc", APP, 1)]);
                data["clients"][0]["floating"] = json!(true);
                data["clients"][0]["hidden"] = json!(case == "hidden");
                data["clients"][0]["size"] = json!([800, 520]);
            }
            for c in data["clients"].as_array_mut().unwrap() {
                if c["class"] == APP {
                    c["pid"] = json!(std::process::id());
                    c["acceptsInput"] = json!(case != "other");
                }
            }
        }
        for _ in 0..if case == "rapid" { 10 } else { 1 } {
            bus.call(
                Some(TEST),
                "/StatusNotifierItem",
                "org.kde.StatusNotifierItem",
                "Activate",
                Some(&(14i32, 23i32).to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                1000,
                gio::Cancellable::NONE,
                |r| {
                    r.unwrap();
                },
            );
        }
        wait(&|| {
            state.lock().unwrap()["calls"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v.as_str().unwrap().starts_with("/eval"))
        });
        let data = state.lock().unwrap();
        let code = data["calls"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .as_str()
            .unwrap();
        let restored = matches!(case, "hidden" | "rapid" | "tray");
        assert_eq!(data["activations"], u32::from(restored), "{case}: {data}");
        assert_eq!(data["launches"], 0);
        assert!(
            code.contains(if case == "multiple" {
                "address:0x222"
            } else {
                "address:0xabc"
            }),
            "{case}: {data}"
        );
        assert_eq!(code.contains("window.float"), restored);
        if restored {
            assert!(
                code.contains("workspace=7")
                    && code.contains(if case == "hidden" {
                        "x=-1045,y=258"
                    } else {
                        "x=-965,y=278"
                    }),
                "{code}"
            );
        }
    }
    configure(&bus, &state, "unsupported");
    click("Activate");
    wait(&|| calls.borrow().len() == 3);
    assert_eq!(calls.borrow()[2], ("Activate".into(), (37, 45)));
    assert_eq!(state.lock().unwrap()["launches"], 0);
}
