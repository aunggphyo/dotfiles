use super::*;

#[test]
fn normal_installer_includes_calendar() {
    let temp = tempfile::tempdir().unwrap();
    let module = temp.path().join(crate::waybar::tooltips::INSTALL_PATH);
    mkdir(module.parent().unwrap()).unwrap();
    fs::write(&module, b"previous module").unwrap();
    let retired_paths = crate::install::RETIRED_LAUNCHERS
        .iter()
        .copied()
        .chain([".config/quickshell/spotlight_menus/Cleanup.qml"]);
    for relative in retired_paths.clone() {
        let path = temp.path().join(relative);
        mkdir(path.parent().unwrap()).unwrap();
        fs::write(path, relative).unwrap();
    }
    crate::dispatch(&[
        "--install".into(),
        "--config".into(),
        "--apply".into(),
        "--target-home".into(),
        temp.path().to_str().unwrap().into(),
    ])
    .unwrap();
    let launcher = temp
        .path()
        .join(".local/share/applications/io.github.arch.SshManager.desktop");
    assert!(fs::read_to_string(launcher).unwrap().contains(&format!(
        r#"Exec="{}/.local/bin/arch" ssh manager"#,
        temp.path().display()
    )));
    assert_eq!(
        fs::read(
            temp.path()
                .join(".local/share/icons/hicolor/scalable/apps/io.github.arch.SshManager.svg")
        )
        .unwrap(),
        fs::read(repo().join("assets/desktop/io.github.arch.SshManager.svg")).unwrap()
    );
    assert!(!temp.path().join("assets/desktop").exists());
    let chooser = ".local/lib/arch/chooser.so";
    assert_eq!(
        fs::read(temp.path().join(chooser)).unwrap(),
        include_bytes!(concat!(env!("OUT_DIR"), "/chooser.so")).as_slice()
    );
    let portal = ".config/systemd/user/xdg-desktop-portal-gtk.service.d/chooser.conf";
    assert!(
        fs::read_to_string(temp.path().join(portal))
            .unwrap()
            .contains(&format!("GTK3_MODULES=%h/{chooser}"))
    );
    let popup = ".config/waybar/calendar/shell.qml";
    assert_eq!(
        fs::read(temp.path().join(popup)).unwrap(),
        fs::read(repo().join(popup)).unwrap()
    );
    assert!(temp.path().join(crate::desktop::INSTALL_PATH).is_file());
    assert_eq!(fs::read(&module).unwrap(), crate::waybar::tooltips::MODULE);
    let backup_root = temp.path().join(".local/state/arch").join("backups");
    let backup = fs::read_dir(backup_root)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(
        fs::read(backup.join(crate::waybar::tooltips::INSTALL_PATH)).unwrap(),
        b"previous module"
    );
    let journal: Vec<crate::install::JournalEntry> =
        read_json(&backup.join("restore.json")).unwrap();
    for relative in retired_paths.clone() {
        assert!(!temp.path().join(relative).exists());
        assert_eq!(fs::read_to_string(backup.join(relative)).unwrap(), relative);
        assert!(
            journal
                .iter()
                .any(|entry| entry.path == relative && entry.existed)
        );
    }
    assert!(
        journal
            .iter()
            .any(|entry| entry.path == crate::waybar::tooltips::INSTALL_PATH && entry.existed)
    );
    let installed_at = |path| journal.iter().position(|entry| entry.path == path).unwrap();
    let motion = installed_at(".config/quickshell/shared/motion/PopupTransition.qml");
    let calendar_import = installed_at(".config/waybar/calendar/motion");
    assert!(motion < installed_at(".config/quickshell/shared/SpotlightPopup.qml"));
    assert!(motion < calendar_import && calendar_import < installed_at(popup));
    let modules: serde_json::Value =
        read_json(&temp.path().join(".config/waybar/modules")).unwrap();
    assert_eq!(
        modules["clock"]["on-click"],
        "busctl --user --auto-start=no call org.arch.Notify /org/arch/Notify org.arch.Notify TogglePopup s calendar 2>/dev/null || exec $HOME/.local/bin/arch calendar"
    );
    let css = fs::read_to_string(temp.path().join(".config/waybar/style.css")).unwrap();
    assert!(css.contains("BEGIN waybar-calendar palette"));
    let rules = fs::read_to_string(
        temp.path()
            .join(".config/hypr/user_configs/user_layer_rules.lua"),
    )
    .unwrap();
    assert!(rules.contains("name = \"waybar-calendar\""));
    assert!(
        temp.path()
            .join(".config/arch/lockscreen/pam/fingerprint")
            .is_file()
    );
    assert!(!temp.path().join(".config/quickshell/lockscreen").exists());
    let idle = fs::read_to_string(temp.path().join(".config/hypr/hypridle.conf")).unwrap();
    assert!(idle.contains("lock_cmd = $HOME/.local/bin/arch __session-lock"));
    crate::install::rollback(temp.path(), &backup, &journal).unwrap();
    assert_eq!(fs::read(&module).unwrap(), b"previous module");
    for relative in retired_paths {
        assert_eq!(
            fs::read_to_string(temp.path().join(relative)).unwrap(),
            relative
        );
    }
}

#[test]
fn cargo_flag_commands_route_and_reject_conflicting_actions() {
    for args in [
        vec!["--help"],
        vec!["--install", "--help"],
        vec!["--update", "--help"],
        vec!["capture", "--help"],
        vec!["--install", "--dry-run", "--packages"],
    ] {
        crate::dispatch(&args.into_iter().map(str::to_owned).collect::<Vec<_>>()).unwrap();
    }
    for args in [
        vec!["--install", "--update"],
        vec!["--update", "--install"],
        vec!["--seal", "--apply"],
        vec!["--unknown"],
    ] {
        assert!(crate::dispatch(&args.into_iter().map(str::to_owned).collect::<Vec<_>>()).is_err());
    }
}

#[test]
fn waybar_integrates_with_existing_desktop() {
    let groups: serde_json::Value =
        read_json(&repo().join(".config/waybar/modulesgroups")).unwrap();
    assert_eq!(
        groups["group/controls"]["modules"],
        serde_json::json!([
            "custom/network_popup",
            "custom/bluetooth_popup",
            "custom/quick_settings",
            "custom/notifications"
        ])
    );
    let modules: serde_json::Value =
        read_json(&repo().join(".config/waybar/modulescustom")).unwrap();
    let tray: serde_json::Value = read_json(&repo().join(".config/waybar/modules")).unwrap();
    for (kind, applet) in [("network", "nm-applet"), ("bluetooth", "blueman")] {
        assert_eq!(tray["tray"]["icons"][applet], false);
        assert_eq!(
            modules[format!("custom/{kind}_popup")]["on-click"],
            format!(
                "busctl --user --auto-start=no call org.arch.Notify /org/arch/Notify org.arch.Notify TogglePopup s {kind} 2>/dev/null || exec $HOME/.local/bin/arch connectivity {kind}"
            )
        );
    }
    assert_eq!(
        modules["custom/quick_settings"]["on-click"],
        "busctl --user --auto-start=no call org.arch.Notify /org/arch/Notify org.arch.Notify TogglePopup s quick 2>/dev/null || exec $HOME/.local/bin/arch notify-client --quick-settings"
    );
    let waybar =
        crate::snapshot::jsonc(&fs::read_to_string(repo().join(".config/waybar/config")).unwrap())
            .unwrap();
    assert_eq!(
        waybar["modules-center"],
        serde_json::json!(["group/controls#time"])
    );
    assert_eq!(
        groups["group/controls#time"]["modules"],
        serde_json::json!(["clock"])
    );
    assert_eq!(
        groups["group/connectivity"]["modules"],
        serde_json::json!(["tray"])
    );
    assert_eq!(
        groups["group/status"]["modules"],
        serde_json::json!(["custom/battery", "custom/power"])
    );
    let bell = &modules["custom/notifications"];
    assert_eq!(bell["format"], "{icon}");
    assert_eq!(bell["exec-on-event"], false);
    assert!(bell.get("tooltip-format").is_none());
    for prefix in ["", "inhibited-", "dnd-", "dnd-inhibited-"] {
        let glyph = if prefix.starts_with("dnd-") {
            '\u{100008}'
        } else {
            '\u{100007}'
        };
        for suffix in ["none", "notification"] {
            assert_eq!(
                bell["format-icons"][format!("{prefix}{suffix}")],
                glyph.to_string()
            );
        }
    }
    assert_eq!(tray["custom/battery"]["format"], "{}");
    assert_eq!(
        waybar["modules-right"],
        serde_json::json!(["group/connectivity", "group/controls", "group/status"])
    );
    assert!(groups.get("group/controls#power").is_none());
    let temp = tempfile::tempdir().unwrap();
    install(&repo(), temp.path(), true, false).unwrap();
    assert_eq!(
        fs::read(temp.path().join(".config/waybar/modulesgroups")).unwrap(),
        fs::read(repo().join(".config/waybar/modulesgroups")).unwrap()
    );
}

#[test]
fn apply_thunar_preserves_nested_arrays_and_reads_saved_icon_size() {
    let mut sys = Fake::default();
    crate::install::thunar::apply(
        &repo().join(".config/xfce4/xfconf/xfce-perchannel-xml/thunar.xml"),
        &mut sys,
    )
    .unwrap();
    assert!(sys.commands.iter().any(|(cmd, args, _)| {
        cmd == "xfconf-query" && args[3] == "/shortcuts-icon-size" && args[6] == "string"
    }));

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("thunar.xml");
    fs::write(
        &file,
        r#"<channel name="thunar"><property name="view" type="empty">
        <property name="columns" type="array"><value type="string" value="A &amp; B"/>
        <value type="int" value="2"/></property></property></channel>"#,
    )
    .unwrap();
    sys.commands.clear();
    crate::install::thunar::apply(&file, &mut sys).unwrap();
    assert_eq!(sys.commands.len(), 1);
    assert_eq!(
        sys.commands[0].1,
        [
            "-c",
            "thunar",
            "-p",
            "/view/columns",
            "-n",
            "--force-array",
            "-t",
            "string",
            "-s",
            "A & B",
            "-t",
            "int",
            "-s",
            "2",
        ]
    );
}
