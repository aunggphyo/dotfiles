use super::*;
#[test]
#[ignore = "Wayland and Quickshell"]
fn popup_session() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    icons_at(dir);
    fs::create_dir(dir.join("waybar")).unwrap();
    for item in ["quickshell", "waybar/calendar", "waybar/style.css"] {
        run(Command::new("cp")
            .arg("-a")
            .arg(Path::new(".config").join(item))
            .arg(dir.join(item)));
    }
    let runtime = PathBuf::from(env::var_os("XDG_RUNTIME_DIR").unwrap());
    let display = runtime.join(env::var_os("WAYLAND_DISPLAY").unwrap());
    let isolated = tempfile::Builder::new()
        .prefix("popup-")
        .tempdir_in(&runtime)
        .unwrap();
    symlink(display, isolated.path().join("wayland")).unwrap();
    let log = dir.join("log");
    let file = fs::File::create(&log).unwrap();
    let mut process = Process(
        Command::new("qs")
            .args(["--no-color", "-p"])
            .arg(dir.join("quickshell/spotlight_menus/shell.qml"))
            .env("XDG_CONFIG_HOME", dir)
            .env("WAYLAND_DISPLAY", "wayland")
            .env("XDG_RUNTIME_DIR", isolated.path())
            .env("ARCH_MENUS_PRELOAD", "1")
            .env_remove("ARCH_SPOTLIGHT_SOCKET")
            .env_remove("ARCH_WALLPAPER_SOCKET")
            .stdout(file.try_clone().unwrap())
            .stderr(file)
            .spawn()
            .unwrap(),
    );
    let start = Instant::now();
    for menu in [
        "spotlightMenus",
        "search",
        "workspaceLayout",
        "batteryMenu",
        "calendar",
        "wallpaper",
        "connectivity",
    ] {
        let mut client = loop {
            if let Ok(c) =
                UnixStream::connect(isolated.path().join(format!("arch-popup-wayland-{menu}")))
            {
                break c;
            }
            assert!(
                start.elapsed().as_secs() < 5 && process.0.try_wait().unwrap().is_none(),
                "{menu}: {}",
                read(&log)
            );
            sleep(10);
        };
        client
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        writeln!(client, "{}", json!({"configHome":"","args":[]})).unwrap();
        assert_eq!(
            BufReader::new(client).lines().next().unwrap().unwrap(),
            "unavailable",
            "{menu}"
        );
    }
    assert!(!isolated.path().join("arch-popup-wayland-cleanup").exists());
    drop(process);
    let log = read(log);
    for e in [
        "Failed to load",
        "Binding loop",
        "Unable to assign",
        "TypeError",
    ] {
        assert!(!log.contains(e), "{log}");
    }
}
