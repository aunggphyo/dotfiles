use super::*;

#[test]
fn icon_assets_and_font_sources_deploy_only_on_apply_and_rollback_cleanly() {
    let fixture = fixture();
    let sources = [
        ("assets/icons/lucide/sample.svg", b"<svg/>".as_slice()),
        (".config/arch/fonts/Example.ttf", b"font fixture".as_slice()),
    ];
    let mut manifest: Manifest = read_json(&fixture.path().join("snapshot.json")).unwrap();
    for (name, data) in sources {
        let path = fixture.path().join(name);
        mkdir(path.parent().unwrap()).unwrap();
        fs::write(&path, data).unwrap();
        manifest
            .files
            .push(Entry::from_file(fixture.path(), &path).unwrap());
    }
    write_json(&fixture.path().join("snapshot.json"), &manifest).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let target = temp.path().join("home");
    install(fixture.path(), &target, false, false).unwrap();
    assert!(!target.exists());
    let font = target.join(".local/share/fonts/Example.ttf");
    mkdir(font.parent().unwrap()).unwrap();
    fs::write(&font, b"original font").unwrap();
    let backup = install(fixture.path(), &target, true, false)
        .unwrap()
        .unwrap();
    assert_eq!(
        fs::read(target.join(".config/arch/icons/lucide/sample.svg")).unwrap(),
        b"<svg/>"
    );
    assert_eq!(fs::read(&font).unwrap(), b"font fixture");
    assert!(!target.join("assets/icons").exists());
    assert!(!target.join(".config/arch/fonts").exists());
    let journal: Vec<JournalEntry> = read_json(&backup.join("restore.json")).unwrap();
    rollback(&target, &backup, &journal).unwrap();
    assert_eq!(fs::read(font).unwrap(), b"original font");
    assert!(!target.join(".config/arch/icons/lucide/sample.svg").exists());
}

#[test]
fn icon_and_font_paths_round_trip_through_snapshot_mapping() {
    for path in [
        "assets/icons/lucide/volume.svg",
        "assets/icons/hicolor/index.theme",
        ".config/arch/fonts/archlucide.ttf",
    ] {
        assert_eq!(
            repository_path(&installation_path(Path::new(path))),
            Path::new(path)
        );
    }
}

#[test]
fn notification_directory_migration_waits_for_apply_and_can_be_rolled_back() {
    let fixture = fixture();
    let source = fixture
        .path()
        .join(".config/arch/notifications/config.json");
    mkdir(source.parent().unwrap()).unwrap();
    fs::write(&source, "new snapshot").unwrap();
    let mut manifest: Manifest = read_json(&fixture.path().join("snapshot.json")).unwrap();
    manifest
        .files
        .push(Entry::from_file(fixture.path(), &source).unwrap());
    write_json(&fixture.path().join("snapshot.json"), &manifest).unwrap();
    let target = tempfile::tempdir().unwrap();
    let old = target.path().join(".config/nox/notifications");
    let new = target.path().join(".config/arch/notifications");
    mkdir(&old.join("icons")).unwrap();
    mkdir(&new).unwrap();
    fs::write(old.join("config.json"), "legacy config").unwrap();
    fs::write(new.join("config.json"), "modern config").unwrap();
    fs::write(old.join("icons/custom.svg"), "custom icon").unwrap();
    fs::write(old.join("style.css"), "legacy style").unwrap();
    fs::write(new.join("style.css"), "modern style").unwrap();
    install(fixture.path(), target.path(), false, false).unwrap();
    assert!(old.join("config.json").is_file());
    assert!(!new.join("icons/custom.svg").exists());
    let backup = install(fixture.path(), target.path(), true, false)
        .unwrap()
        .unwrap();
    assert!(!old.exists());
    assert_eq!(
        fs::read_to_string(new.join("config.json")).unwrap(),
        "modern config"
    );
    assert_eq!(
        fs::read_to_string(new.join("style.css")).unwrap(),
        "modern style"
    );
    assert_eq!(
        fs::read_to_string(new.join("icons/custom.svg")).unwrap(),
        "custom icon"
    );
    assert_eq!(
        fs::read_to_string(backup.join(".config/nox/notifications/config.json")).unwrap(),
        "legacy config"
    );
    let journal: Vec<JournalEntry> = read_json(&backup.join("restore.json")).unwrap();
    rollback(target.path(), &backup, &journal).unwrap();
    assert_eq!(
        fs::read_to_string(old.join("config.json")).unwrap(),
        "legacy config"
    );
    assert_eq!(
        fs::read_to_string(old.join("icons/custom.svg")).unwrap(),
        "custom icon"
    );
    assert_eq!(
        fs::read_to_string(new.join("config.json")).unwrap(),
        "modern config"
    );
    assert!(!new.join("icons/custom.svg").exists());
}

#[test]
fn notification_config_prefers_arch_with_legacy_read_compatibility() {
    let config = tempfile::tempdir().unwrap();
    let old = config.path().join("nox/notifications/config.json");
    let new = config.path().join("arch/notifications/config.json");
    mkdir(old.parent().unwrap()).unwrap();
    fs::write(&old, "legacy").unwrap();
    assert_eq!(notification_file(config.path(), "config.json"), old);
    mkdir(new.parent().unwrap()).unwrap();
    fs::write(&new, "current").unwrap();
    assert_eq!(notification_file(config.path(), "config.json"), new);
}
