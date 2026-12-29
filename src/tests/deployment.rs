use super::*;

#[test]
fn dry_run_does_not_write() {
    let repo = fixture();
    let temp = tempfile::tempdir().unwrap();
    let target = temp.path().join("absent");
    install(repo.path(), &target, false, false).unwrap();
    assert!(!target.exists());
}
#[test]
fn install_backup_repeat_and_rollback() {
    let repo = fixture();
    let temp = tempfile::tempdir().unwrap();
    let target = temp.path().join("home with spaces");
    let config = target.join(".config/hypr/user_configs/monitors.lua");
    mkdir(config.parent().unwrap()).unwrap();
    let service = target.join(".local/share/dbus-1/services/org.freedesktop.secrets.service");
    mkdir(service.parent().unwrap()).unwrap();
    fs::write(&service, "previous activation file").unwrap();
    fs::write(&config, "original").unwrap();
    fs::write(target.join(".config/unrelated"), "keep").unwrap();
    let backup = install_force(repo.path(), &target).unwrap().unwrap();
    assert_eq!(
        fs::read_to_string(&config).unwrap(),
        format!("home={}\n", target.display())
    );
    assert_eq!(
        fs::read_to_string(backup.join(".config/hypr/user_configs/monitors.lua")).unwrap(),
        "original"
    );
    assert!(
        target
            .join(".config/selected")
            .canonicalize()
            .unwrap()
            .starts_with(&target)
    );
    install(repo.path(), &target, true, true).unwrap();
    assert!(
        fs::read_to_string(&config)
            .unwrap()
            .contains("output = \"\"")
    );
    let journal: Vec<JournalEntry> = read_json(&backup.join("restore.json")).unwrap();
    rollback(&target, &backup, &journal).unwrap();
    assert_eq!(fs::read_to_string(config).unwrap(), "original");
    assert_eq!(
        fs::read_to_string(service).unwrap(),
        "previous activation file"
    );
    assert_eq!(
        fs::read_to_string(target.join(".config/unrelated")).unwrap(),
        "keep"
    );
    assert!(!exists(&target.join(".config/selected")));
}
#[test]
fn rejects_parent_and_backup_symlinks() {
    for relative in [".config", ".local/state"] {
        let repo = fixture();
        let temp = tempfile::tempdir().unwrap();
        let target = temp.path().join("home");
        let other = temp.path().join("other");
        mkdir(&other).unwrap();
        let link = target.join(relative);
        mkdir(link.parent().unwrap()).unwrap();
        symlink(&other, &link).unwrap();
        assert!(install(repo.path(), &target, true, false).is_err());
        assert_eq!(fs::read_dir(other).unwrap().count(), 0);
    }
}
#[test]
fn detects_tampering_and_seals_intentional_edit() {
    let repo = fixture();
    fs::write(
        repo.path().join(".config/hypr/user_configs/monitors.lua"),
        "changed",
    )
    .unwrap();
    assert!(entries(repo.path()).is_err());
    snapshot::seal(repo.path()).unwrap();
    assert!(entries(repo.path()).is_ok());
}
#[test]
fn rejects_path_traversal() {
    let repo = fixture();
    let p = repo.path().join("snapshot.json");
    let mut manifest: Manifest = read_json(&p).unwrap();
    manifest.files[0].path = "../outside".into();
    write_json(&p, &manifest).unwrap();
    assert!(entries(repo.path()).is_err());
}
#[test]
fn menu_defaults_to_preview_and_can_cancel() {
    let mut opt = parse(&[]).unwrap();
    assert!(interactive(&mut opt, |_| Ok(String::new())).unwrap());
    assert!(!opt.apply);
    assert!(opt.packages);
    let mut responses = ["2", "y", "", "y", "n"].into_iter();
    assert!(!interactive(&mut opt, |_| Ok(responses.next().unwrap().into())).unwrap());
    assert!(opt.skip_mirrors);
    let mut responses = ["4", "", "y"].into_iter();
    assert!(interactive(&mut opt, |_| Ok(responses.next().unwrap().into())).unwrap());
    assert!(opt.config_only && opt.apply);
    assert!(!opt.packages);
}
#[test]
fn invalid_options_fail() {
    assert!(parse(&["--target-home".into()]).is_err());
    assert!(parse(&["--interactive".into(), "--apply".into()]).is_err());
    assert!(parse(&["--config".into(), "--packages".into()]).is_err());
    let packages = parse(&["--packages".into()]).unwrap();
    assert!(packages.packages && packages.packages_only && !packages.config_only);
    let config = parse(&["--config".into()]).unwrap();
    assert!(config.config_only && !config.packages);
    for removed in ["--packages-only", "--config-only"] {
        assert!(parse(&[removed.into()]).is_err());
    }
    let options = parse(&["--apply".into(), "--dry-run".into()]).unwrap();
    assert!(options.dry_run);
}

#[test]
fn wallpaper_destination_backup_rollback_and_parent_checks() {
    let repo = fixture();
    let asset = repo.path().join("assets/wallpapers/nested/test.svg");
    mkdir(asset.parent().unwrap()).unwrap();
    // Assets must be copied byte-for-byte, even if their text resembles a token.
    fs::write(&asset, "@@DOTFILES_HOME@@").unwrap();
    let manifest_path = repo.path().join("snapshot.json");
    let mut manifest: Manifest = read_json(&manifest_path).unwrap();
    manifest
        .files
        .push(Entry::from_file(repo.path(), &asset).unwrap());
    write_json(&manifest_path, &manifest).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let target = temp.path().join("home");
    let dest = target.join("Pictures/wallpapers/nested/test.svg");
    mkdir(dest.parent().unwrap()).unwrap();
    fs::write(&dest, "original wallpaper").unwrap();
    let backup = install(repo.path(), &target, true, false).unwrap().unwrap();
    assert_eq!(fs::read_to_string(&dest).unwrap(), "@@DOTFILES_HOME@@");
    assert!(asset.exists());
    assert!(!target.join("assets").exists());
    let journal: Vec<JournalEntry> = read_json(&backup.join("restore.json")).unwrap();
    rollback(&target, &backup, &journal).unwrap();
    assert_eq!(fs::read_to_string(&dest).unwrap(), "original wallpaper");
    let unsafe_home = temp.path().join("unsafe-home");
    mkdir(&unsafe_home).unwrap();
    symlink(target.join("Pictures"), unsafe_home.join("Pictures")).unwrap();
    assert!(install(repo.path(), &unsafe_home, true, false).is_err());
}

#[test]
fn repeat_install_merges_repository_changes_and_keeps_local_edits() {
    let repo = fixture();
    let home = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        assert!(
            std::process::Command::new("git")
                .current_dir(repo.path())
                .args([
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.org",
                    "-c",
                    "commit.gpgsign=false"
                ])
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    };
    git(&["init", "-q"]);
    let path = ".config/hypr/user_configs/monitors.lua";
    let commit = |text: &str| {
        fs::write(repo.path().join(path), text).unwrap();
        let manifest = repo.path().join("snapshot.json");
        let mut files: Manifest = read_json(&manifest).unwrap();
        files.files[0] = Entry::from_file(repo.path(), &repo.path().join(path)).unwrap();
        write_json(&manifest, &files).unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "snapshot"]);
    };
    commit("a=1\nb=2\nc=3\n");
    install(repo.path(), home.path(), true, false).unwrap();
    let dest = home.path().join(path);
    fs::write(&dest, "a=9\nb=2\nc=3\n").unwrap();
    commit("a=1\nb=2\nc=4\n");
    install(repo.path(), home.path(), false, false).unwrap();
    assert_eq!(fs::read_to_string(&dest).unwrap(), "a=9\nb=2\nc=3\n");
    install(repo.path(), home.path(), true, false).unwrap();
    assert_eq!(fs::read_to_string(&dest).unwrap(), "a=9\nb=2\nc=4\n");
    assert!(
        install(repo.path(), home.path(), true, false)
            .unwrap()
            .is_none()
    );
}
