use super::*;

#[test]
fn jsonc_preserves_strings_and_removes_comments() {
    let value = snapshot::jsonc(
        "{/* comment */\"url\":\"https://example.test/a,}\",// comment\n\"items\":[\"hi\",],}",
    )
    .unwrap();
    assert_eq!(value["url"], "https://example.test/a,}");
    assert_eq!(value["items"][0], "hi");
    assert!(snapshot::jsonc("{/* unclosed").is_err());
}
#[test]
fn capture_preserves_repository_snapshot_after_install() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    let output = temp.path().join("output");
    install(&repo(), &home, true, false).unwrap();
    mkdir(&output).unwrap();
    let manifest = fs::read(repo().join("snapshot.json")).unwrap();
    fs::write(output.join("snapshot.json"), &manifest).unwrap();

    // A prior manifest must retain bundled images without collecting private ones.
    fs::write(home.join("Pictures/wallpapers/private.png"), b"local only").unwrap();
    let qs = home.join(".config/quickshell");
    fs::write(qs.join("shared/PopupDefaults.js"), "old defaults").unwrap();
    fs::write(qs.join("shared/PopupMotion.qml"), "old motion").unwrap();
    symlink(
        "../shared/PopupDefaults.js",
        qs.join("app_launcher/PopupDefaults.js"),
    )
    .unwrap();
    let rofi = home.join(".config/hypr/rofi");
    symlink(
        ".current_wallpaper",
        rofi.join(".current_wallpaper_HEADLESS-2"),
    )
    .unwrap();

    snapshot::snapshot(&home, &output).unwrap();
    let actual = fs::read(output.join("snapshot.json")).unwrap();
    assert!(
        actual == manifest,
        "install followed by capture changed the manifest"
    );
    assert!(entries(&output).is_ok());
}

#[test]
fn current_snapshot_deploys_to_temporary_home() {
    let temp = tempfile::tempdir().unwrap();
    let target = temp.path().join("home");
    let popup = target.join(".config/quickshell/ssh_manager");
    fs::create_dir_all(&popup).unwrap();
    fs::write(popup.join("shell.qml"), "legacy").unwrap();
    symlink(
        "../shared/SpotlightPopup.qml",
        popup.join("SpotlightPopup.qml"),
    )
    .unwrap();
    install(&repo(), &target, true, true).unwrap();
    assert!(!popup.join("shell.qml").exists());
    assert!(fs::symlink_metadata(popup.join("SpotlightPopup.qml")).is_err());
    assert!(
        target
            .join(".config/quickshell/shared/SpotlightPopup.qml")
            .is_file()
    );
    assert_eq!(
        fs::read(target.join(".config/zed/settings.json")).unwrap(),
        fs::read(repo().join(".config/zed/settings.json")).unwrap()
    );
    for path in ["config.json", "style.css", "icons/volume-high.png"] {
        assert!(
            target
                .join(".config/arch/notifications")
                .join(path)
                .is_file()
        );
    }
    assert_eq!(
        fs::read(target.join(".local/share/fonts/ArchLucide.ttf")).unwrap(),
        fs::read(repo().join(".config/arch/fonts/archlucide.ttf")).unwrap()
    );
    assert_eq!(
        fs::read(target.join(".config/arch/icons/lucide/volume.svg")).unwrap(),
        fs::read(repo().join("assets/icons/lucide/volume.svg")).unwrap()
    );
    assert!(!target.join(".config/swaync").exists());
    assert!(
        !target
            .join(".config/systemd/user/swaync.service.d")
            .exists()
    );
    fs::write(target.join(".config/mpv/README.md"), "old readme").unwrap();
    fs::write(
        target.join(".config/quickshell/shared/Lucide.js"),
        "old registry",
    )
    .unwrap();
    symlink(
        "../shared/Lucide.js",
        target.join(".config/quickshell/app_launcher/Lucide.js"),
    )
    .unwrap();
    let captured = tempfile::tempdir().unwrap();
    snapshot::snapshot(&target, captured.path()).unwrap();
    let activation = ".local/share/dbus-1/services/org.freedesktop.secrets.service";
    assert_eq!(
        hash(&target.join(activation)).unwrap(),
        "e8229b190f844d06ca3722b46f40a6547f9595a467172d6ad881793a2391b1bd"
    );
    assert!(!captured.path().join(activation).exists());
    assert_eq!(
        fs::read(captured.path().join(".config/arch/fonts/archlucide.ttf")).unwrap(),
        fs::read(repo().join(".config/arch/fonts/archlucide.ttf")).unwrap()
    );
    let calendar_icon = Path::new(".config/waybar/calendar/lucide.js");
    assert_eq!(
        fs::read_link(captured.path().join(calendar_icon)).unwrap(),
        fs::read_link(repo().join(calendar_icon)).unwrap()
    );
    for path in [
        ".config/mpv/readme.md",
        ".config/quickshell/shared/lucide.js",
    ] {
        assert_eq!(
            fs::read(captured.path().join(path)).unwrap(),
            fs::read(repo().join(path)).unwrap()
        );
    }
    assert_eq!(
        fs::read(captured.path().join("assets/icons/lucide/volume.svg")).unwrap(),
        fs::read(repo().join("assets/icons/lucide/volume.svg")).unwrap()
    );
    for (path, _) in DESKTOP_FILES {
        assert_eq!(
            fs::read(captured.path().join(path)).unwrap(),
            fs::read(repo().join(path)).unwrap()
        );
    }
    assert!(!captured.path().join(".local").exists());
    assert!(!captured.path().join(".config/arch/icons").exists());
    for path in [
        ".config/hypr/hyprlock-1080p.conf",
        ".config/hypr/hyprlock-2k.conf",
    ] {
        let expected = fs::read(repo().join(path)).unwrap();
        assert_eq!(fs::read(target.join(path)).unwrap(), expected);
        assert_eq!(fs::read(captured.path().join(path)).unwrap(), expected);
    }
    for asset in [
        "eclipse-mountains.png",
        "profile-avatar.png",
        "password-frame.png",
        "power.svg",
        "restart.svg",
        "suspend.svg",
    ] {
        let path = Path::new(".config/hypr/lock-assets").join(asset);
        let repo_path = Path::new("assets/hyprlock").join(asset);
        let original = fs::read(repo().join(&repo_path)).unwrap();
        assert_eq!(fs::read(target.join(&path)).unwrap(), original);
        assert_eq!(
            fs::read(captured.path().join(&repo_path)).unwrap(),
            original
        );
        assert!(!target.join(&repo_path).exists());
        assert!(!captured.path().join(&path).exists());
    }
    assert!(
        entries(captured.path())
            .unwrap()
            .iter()
            .all(|e| !e.path.ends_with(".sh"))
    );
    for entry in entries(&repo()).unwrap() {
        assert!(
            target
                .join(installation_path(Path::new(&entry.path)))
                .exists()
        );
    }
}

#[test]
fn backup_selects_active_dependencies_and_prunes_only_managed_files() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    let output = temp.path().join("repo");
    let hypr = home.join(".config/hypr");
    mkdir(&home.join(".config/zed/themes")).unwrap();
    for name in [
        "settings.json",
        "keymap.json",
        "themes/custom.json",
        "private.json",
    ] {
        fs::write(home.join(".config/zed").join(name), "{}\n").unwrap();
    }
    mkdir(&home.join(".config/wlogout/icons")).unwrap();
    fs::write(
        home.join(".config/wlogout/style.css"),
        "#lock { background-image: url(\"icons/solid-lock.svg\"); }",
    )
    .unwrap();
    fs::write(home.join(".config/wlogout/icons/solid-lock.svg"), "<svg/>").unwrap();
    fs::write(
        home.join(".config/wlogout/icons/unused.png"),
        "old gallery asset",
    )
    .unwrap();
    for dir in [
        "lua",
        "scripts",
        "waybar/layouts",
        "waybar/styles",
        "rofi/themes",
        "wallust/templates",
    ] {
        mkdir(&hypr.join(dir)).unwrap();
    }
    fs::write(hypr.join("hyprland.lua"), "load_module(\"startup\")\n").unwrap();
    fs::write(
        hypr.join("lua/startup.lua"),
        "  \"$HOME/.config/hypr/initial-boot.sh\",\n",
    )
    .unwrap();
    fs::write(hypr.join("waybar/layouts/selected.jsonc"), "{\"include\":[\"$HOME/.config/hypr/waybar/modules\"],\"modules-left\":[\"group/active\"],}").unwrap();
    fs::write(hypr.join("waybar/modules"), "{\"group/active\":{\"modules\":[\"custom/used\"]},\"custom/used\":{\"exec\":\"used.lua\"},\"custom/unused\":{\"exec\":\"unused.lua\"}}").unwrap();
    fs::write(
        hypr.join("scripts/used.lua"),
        "local rofi_config = \"$HOME/.config/hypr/rofi/config.rasi\"\n",
    )
    .unwrap();
    fs::write(hypr.join("scripts/unused.lua"), "return {}\n").unwrap();
    // Obsolete shell backends must not be captured by the native snapshot.
    fs::write(
        hypr.join("scripts/airplanemode.sh"),
        "#!/bin/sh\necho mock\n",
    )
    .unwrap();
    fs::write(
        hypr.join("rofi/config.rasi"),
        "@theme \"themes/active.rasi\"\n",
    )
    .unwrap();
    fs::write(hypr.join("rofi/themes/active.rasi"), "* { spacing: 0; }").unwrap();
    fs::write(hypr.join("rofi/themes/unused.rasi"), "* { spacing: 1; }").unwrap();
    fs::write(hypr.join("waybar/styles/dark.css"), "* { color: white; }\n").unwrap();
    symlink("layouts/selected.jsonc", hypr.join("waybar/config")).unwrap();
    symlink("styles/dark.css", hypr.join("waybar/style.css")).unwrap();
    mkdir(&home.join("Pictures")).unwrap();
    fs::write(home.join("Pictures/selected.png"), [0xff, 0x00, 0x80]).unwrap();
    symlink(
        home.join("Pictures/selected.png"),
        hypr.join("rofi/.current_wallpaper"),
    )
    .unwrap();
    snapshot::snapshot(&home, &output).unwrap();
    let files = entries(&output).unwrap();
    for name in ["settings.json", "keymap.json", "themes/custom.json"] {
        assert!(
            files
                .iter()
                .any(|e| e.path == format!(".config/zed/{name}"))
        );
    }
    assert!(!output.join(".config/zed/private.json").exists());
    let deployed = temp.path().join("deployed");
    mkdir(&deployed.join(".config/zed")).unwrap();
    fs::write(
        deployed.join(".config/zed/settings.json"),
        "original settings",
    )
    .unwrap();
    let backup = install_force(&output, &deployed).unwrap().unwrap();
    assert_eq!(
        fs::read_to_string(deployed.join(".config/zed/settings.json")).unwrap(),
        "{}\n"
    );
    assert_eq!(
        fs::read_to_string(backup.join(".config/zed/settings.json")).unwrap(),
        "original settings"
    );
    assert!(output.join(".config/wlogout/icons/solid-lock.svg").exists());
    assert!(!output.join(".config/wlogout/icons/unused.png").exists());
    assert!(output.join(".config/hypr/rofi/themes/active.rasi").exists());
    assert!(!output.join(".config/hypr/rofi/themes/unused.rasi").exists());
    assert!(files.iter().any(|e| e.path.ends_with("scripts/used.lua")));
    assert!(!files.iter().any(|e| e.path.ends_with("unused.lua")));
    let bank: serde_json::Value = read_json(&output.join(".config/waybar/modules")).unwrap();
    assert!(bank.get("custom/unused").is_none());
    assert!(
        fs::read_to_string(output.join(".config/waybar/config"))
            .unwrap()
            .contains("$HOME/.config/waybar/modules")
    );
    assert_eq!(
        fs::read(output.join("assets/wallpapers/selected.png")).unwrap(),
        [0xff, 0x00, 0x80]
    );
    assert!(
        !fs::read_to_string(output.join(".config/hypr/lua/startup.lua"))
            .unwrap()
            .contains("fcitx5 -d")
    );
    fs::write(output.join("unrelated.txt"), "keep me").unwrap();
    fs::write(
        hypr.join("waybar/layouts/new.jsonc"),
        "{\"include\":[\"$HOME/.config/hypr/waybar/modules\"],\"modules-left\":[]}",
    )
    .unwrap();
    fs::remove_file(hypr.join("waybar/config")).unwrap();
    symlink("layouts/new.jsonc", hypr.join("waybar/config")).unwrap();
    snapshot::snapshot(&home, &output).unwrap();
    assert!(
        !output
            .join(".config/waybar/layouts/selected.jsonc")
            .exists()
    );
    assert!(!output.join(".config/hypr/scripts/used.lua").exists());
    assert!(!output.join(".config/hypr/scripts/airplanemode.sh").exists());
    assert_eq!(
        fs::read_to_string(output.join("unrelated.txt")).unwrap(),
        "keep me"
    );
    assert!(entries(&output).is_ok());
    let deployed = temp.path().join("deployed");
    install(&output, &deployed, true, false).unwrap();
    assert_eq!(
        deployed
            .join(".config/hypr/rofi/.current_wallpaper")
            .canonicalize()
            .unwrap(),
        deployed.join("Pictures/wallpapers/selected.png")
    );
    assert!(!deployed.join("assets").exists());
    let roundtrip = temp.path().join("roundtrip");
    snapshot::snapshot(&deployed, &roundtrip).unwrap();
    assert_eq!(
        fs::read(roundtrip.join("assets/wallpapers/selected.png")).unwrap(),
        [0xff, 0x00, 0x80]
    );
}
