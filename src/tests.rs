use crate::{common::*, install::*, snapshot};
use std::{
    cell::Cell,
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
};

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    mkdir(&dir.path().join(".config/hypr/UserConfigs")).unwrap();
    let p = dir.path().join(".config/hypr/UserConfigs/monitors.lua");
    fs::write(&p, "home=@@DOTFILES_HOME@@\n").unwrap();
    let link = dir.path().join(".config/selected");
    symlink("hypr/UserConfigs/monitors.lua", &link).unwrap();
    write_json(
        &dir.path().join("snapshot.json"),
        &Manifest {
            format: 1,
            files: vec![
                Entry::from_file(dir.path(), &p).unwrap(),
                Entry::from_file(dir.path(), &link).unwrap(),
            ],
        },
    )
    .unwrap();
    dir
}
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
    let config = target.join(".config/hypr/UserConfigs/monitors.lua");
    mkdir(config.parent().unwrap()).unwrap();
    fs::write(&config, "original").unwrap();
    fs::write(target.join(".config/unrelated"), "keep").unwrap();
    let backup = install(repo.path(), &target, true, false).unwrap().unwrap();
    assert_eq!(
        fs::read_to_string(&config).unwrap(),
        format!("home={}\n", target.display())
    );
    assert_eq!(
        fs::read_to_string(backup.join(".config/hypr/UserConfigs/monitors.lua")).unwrap(),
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
        repo.path().join(".config/hypr/UserConfigs/monitors.lua"),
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
    let mut responses = ["2", "y", "", "n"].into_iter();
    assert!(!interactive(&mut opt, |_| Ok(responses.next().unwrap().into())).unwrap());
    let mut responses = ["4", "", "y"].into_iter();
    assert!(interactive(&mut opt, |_| Ok(responses.next().unwrap().into())).unwrap());
    assert!(opt.config_only && opt.apply);
    assert!(!opt.packages);
}
#[test]
fn invalid_options_fail() {
    assert!(parse(&["--target-home".into()]).is_err());
    assert!(parse(&["--interactive".into(), "--apply".into()]).is_err());
    assert!(parse(&["--config-only".into(), "--packages-only".into()]).is_err());
    let options = parse(&["--apply".into(), "--dry-run".into()]).unwrap();
    assert!(options.dry_run);
}
#[derive(Default)]
struct Fake {
    installed: Cell<bool>,
    commands: Vec<(String, Vec<String>, Option<PathBuf>)>,
    fail_build: bool,
    root: bool,
}
impl System for Fake {
    fn which(&self, _: &str) -> bool {
        self.installed.get()
    }
    fn is_arch(&self) -> bool {
        true
    }
    fn is_root(&self) -> Result<bool> {
        Ok(self.root)
    }
    fn run(&mut self, cmd: &str, args: &[String], cwd: Option<&Path>) -> Result<()> {
        self.commands
            .push((cmd.into(), args.to_vec(), cwd.map(Path::to_owned)));
        if cmd == "makepkg" {
            if self.fail_build {
                return fail("build failed");
            }
            self.installed.set(true);
        }
        if cmd == "git"
            && args
                .iter()
                .any(|a| a == "https://github.com/ohmyzsh/ohmyzsh.git")
        {
            let checkout = Path::new(args.last().unwrap());
            mkdir(checkout)?;
            fs::write(checkout.join("oh-my-zsh.sh"), "# fixture")?;
            if self.fail_build {
                return fail("clone failed");
            }
        }
        Ok(())
    }
}
#[test]
fn oh_my_zsh_preview_install_and_repeat_preserve_user_files() {
    let temp = tempfile::tempdir().unwrap();
    let target = temp.path().join("home with spaces");
    let mut sys = Fake {
        installed: Cell::new(true),
        ..Default::default()
    };
    oh_my_zsh(&target, false, &mut sys).unwrap();
    assert!(!target.exists());
    assert!(sys.commands.is_empty());
    mkdir(&target).unwrap();
    fs::write(target.join(".zshrc"), "existing shell configuration").unwrap();
    oh_my_zsh(&target, true, &mut sys).unwrap();
    let custom = target.join(".oh-my-zsh/custom");
    mkdir(&custom).unwrap();
    fs::write(custom.join("local.zsh"), "keep me").unwrap();
    oh_my_zsh(&target, true, &mut sys).unwrap();
    assert_eq!(sys.commands.len(), 1);
    assert_eq!(
        fs::read_to_string(custom.join("local.zsh")).unwrap(),
        "keep me"
    );
    assert_eq!(
        fs::read_to_string(target.join(".zshrc")).unwrap(),
        "existing shell configuration"
    );
}

#[test]
fn oh_my_zsh_failed_clone_cleans_up_and_existing_conflict_is_preserved() {
    let temp = tempfile::tempdir().unwrap();
    let mut sys = Fake {
        installed: Cell::new(true),
        fail_build: true,
        ..Default::default()
    };
    assert!(oh_my_zsh(temp.path(), true, &mut sys).is_err());
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
    fs::write(temp.path().join(".oh-my-zsh"), "unrelated").unwrap();
    assert!(oh_my_zsh(temp.path(), true, &mut sys).is_err());
    assert_eq!(sys.commands.len(), 1);
    assert_eq!(
        fs::read_to_string(temp.path().join(".oh-my-zsh")).unwrap(),
        "unrelated"
    );
}

#[test]
fn managed_zshrc_is_backed_up_and_restored() {
    let temp = tempfile::tempdir().unwrap();
    fs::write(temp.path().join(".zshrc"), "original zshrc").unwrap();
    fs::write(temp.path().join(".zshrc.local"), "local settings").unwrap();
    let backup = install(&repo(), temp.path(), true, false).unwrap().unwrap();
    assert_eq!(
        fs::read(temp.path().join(".zshrc")).unwrap(),
        fs::read_to_string(repo().join(".config/zsh/.zshrc"))
            .unwrap()
            .replace("@@DOTFILES_HOME@@", temp.path().to_str().unwrap())
            .as_bytes()
    );
    assert!(!temp.path().join(".config/zsh/.zshrc").exists());
    let captured = tempfile::tempdir().unwrap();
    snapshot::snapshot(temp.path(), captured.path()).unwrap();
    assert_eq!(
        fs::read(captured.path().join(".config/zsh/.zshrc")).unwrap(),
        fs::read(repo().join(".config/zsh/.zshrc")).unwrap()
    );
    assert!(!captured.path().join(".zshrc").exists());
    let journal: Vec<JournalEntry> = read_json(&backup.join("restore.json")).unwrap();
    rollback(temp.path(), &backup, &journal).unwrap();
    assert_eq!(
        fs::read_to_string(temp.path().join(".zshrc")).unwrap(),
        "original zshrc"
    );
    assert_eq!(
        fs::read_to_string(temp.path().join(".zshrc.local")).unwrap(),
        "local settings"
    );
}
#[test]
fn existing_yay_skips_bootstrap() {
    let home = tempfile::tempdir().unwrap();
    let mut sys = Fake {
        installed: Cell::new(true),
        ..Default::default()
    };
    packages(true, "yay", home.path(), &mut sys).unwrap();
    assert_eq!(
        sys.commands
            .iter()
            .map(|c| c.0.as_str())
            .collect::<Vec<_>>(),
        ["sudo", "sudo", "yay", "sudo"]
    );
    assert_eq!(
        sys.commands[0].1,
        ["./.config/pacman/UpdateMirrors.sh", "--install"]
    );
    assert_eq!(sys.commands[0].2, Some(repo()));
    assert!(sys.commands[1].1.contains(&"reflector".into()));
    assert_eq!(
        sys.commands[3].1,
        [
            "systemctl",
            "enable",
            "--now",
            "NetworkManager.service",
            "bluetooth.service"
        ]
    );
}
#[test]
fn missing_yay_bootstraps_before_aur_packages() {
    let home = tempfile::tempdir().unwrap();
    let mut sys = Fake::default();
    packages(true, "yay", home.path(), &mut sys).unwrap();
    assert_eq!(
        sys.commands
            .iter()
            .map(|c| c.0.as_str())
            .collect::<Vec<_>>(),
        ["sudo", "sudo", "git", "makepkg", "yay", "sudo"]
    );
    assert!(sys.commands[1].1.contains(&"base-devel".into()));
    assert_eq!(sys.commands[3].1, ["-si"]);
    assert_eq!(
        sys.commands[3].2.as_ref().unwrap().to_str().unwrap(),
        sys.commands[2].1[2]
    );
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
}
#[test]
fn failed_build_stops_and_cleans_up() {
    let home = tempfile::tempdir().unwrap();
    let mut sys = Fake {
        fail_build: true,
        ..Default::default()
    };
    assert!(packages(true, "yay", home.path(), &mut sys).is_err());
    assert!(!sys.commands.iter().any(|c| c.0 == "yay"));
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
}
#[test]
fn packages_dry_run_and_root_guard_run_no_commands() {
    let home = tempfile::tempdir().unwrap();
    let mut sys = Fake::default();
    packages(false, "yay", home.path(), &mut sys).unwrap();
    assert!(sys.commands.is_empty());
    sys.root = true;
    assert!(packages(true, "yay", home.path(), &mut sys).is_err());
    assert!(sys.commands.is_empty());
}
#[test]
fn installer_detects_arch_from_os_release() {
    assert!(crate::install::is_arch_release("ID=arch\n"));
    assert!(crate::install::is_arch_release(
        "ID=endeavouros\nID_LIKE=arch\n"
    ));
    assert!(!crate::install::is_arch_release(
        "ID=debian\nID_LIKE=debian\n"
    ));
}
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
fn current_snapshot_deploys_to_temporary_home() {
    let temp = tempfile::tempdir().unwrap();
    let target = temp.path().join("home");
    install(&repo(), &target, true, true).unwrap();
    assert_eq!(
        fs::read(target.join(".config/zed/settings.json")).unwrap(),
        fs::read(repo().join(".config/zed/settings.json")).unwrap()
    );
    let language_helper = ".config/hypr/scripts/FcitxLanguage.sh";
    assert_eq!(
        fs::read(target.join(language_helper)).unwrap(),
        fs::read(repo().join(language_helper)).unwrap()
    );
    let captured = tempfile::tempdir().unwrap();
    snapshot::snapshot(&target, captured.path()).unwrap();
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
            .any(|e| e.path == language_helper)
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
fn normal_installer_includes_calendar() {
    let temp = tempfile::tempdir().unwrap();
    crate::dispatch(&[
        "--install".into(),
        "--config-only".into(),
        "--apply".into(),
        "--target-home".into(),
        temp.path().to_str().unwrap().into(),
    ])
    .unwrap();
    let popup = ".config/quickshell/waybar-calendar/shell.qml";
    assert_eq!(
        fs::read(temp.path().join(popup)).unwrap(),
        fs::read(repo().join(popup)).unwrap()
    );
    assert!(temp.path().join(crate::desktop::INSTALL_PATH).is_file());
    let modules: serde_json::Value =
        read_json(&temp.path().join(".config/hypr/waybar/Modules")).unwrap();
    assert_eq!(
        modules["clock"]["on-click"],
        "$HOME/.local/bin/dotfiles-desktop --calendar"
    );
    let css = fs::read_to_string(temp.path().join(".config/hypr/waybar/style.css")).unwrap();
    assert!(css.contains("BEGIN waybar-calendar palette"));
    let rules = fs::read_to_string(
        temp.path()
            .join(".config/hypr/UserConfigs/user_layer_rules.lua"),
    )
    .unwrap();
    assert!(rules.contains("name = \"waybar-calendar\""));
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
    fs::write(hypr.join("waybar/modules"), "{\"group/active\":{\"modules\":[\"custom/used\"]},\"custom/used\":{\"exec\":\"used.sh\"},\"custom/unused\":{\"exec\":\"unused.sh\"}}").unwrap();
    fs::write(
        hypr.join("scripts/used.sh"),
        "#!/bin/sh\nrofi -config \"$HOME/.config/hypr/rofi/config.rasi\"\n",
    )
    .unwrap();
    fs::write(hypr.join("scripts/unused.sh"), "#!/bin/sh\necho unused\n").unwrap();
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
    let backup = install(&output, &deployed, true, false).unwrap().unwrap();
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
    assert!(files.iter().any(|e| e.path.ends_with("scripts/used.sh")));
    assert!(!files.iter().any(|e| e.path.ends_with("unused.sh")));
    let bank: serde_json::Value = read_json(&output.join(".config/hypr/waybar/modules")).unwrap();
    assert!(bank.get("custom/unused").is_none());
    assert_eq!(
        fs::read(output.join("assets/wallpapers/selected.png")).unwrap(),
        [0xff, 0x00, 0x80]
    );
    assert!(
        fs::read_to_string(output.join(".config/hypr/lua/startup.lua"))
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
            .join(".config/hypr/waybar/layouts/selected.jsonc")
            .exists()
    );
    assert!(!output.join(".config/hypr/scripts/used.sh").exists());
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
fn cargo_flag_commands_route_and_reject_conflicting_actions() {
    for args in [
        vec!["--help"],
        vec!["--install", "--help"],
        vec!["--update", "--help"],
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
fn vpn_integrates_with_existing_desktop() {
    let modules: serde_json::Value =
        read_json(&repo().join(".config/hypr/waybar/UserModules")).unwrap();
    let vpn = &modules["custom/vpn"];
    assert_eq!(vpn["return-type"], "json");
    assert_eq!(
        vpn["exec"],
        "$HOME/.local/bin/dotfiles-desktop --outline waybar"
    );
    assert_eq!(
        vpn["on-click"],
        "$HOME/.local/bin/dotfiles-desktop --outline popup"
    );
    assert!(vpn.get("on-click-right").is_none());
    let groups: serde_json::Value =
        read_json(&repo().join(".config/hypr/waybar/ModulesGroups")).unwrap();
    assert_eq!(
        groups["group/vpn"]["modules"],
        serde_json::json!(["custom/vpn"])
    );
    assert!(
        groups["group/connectivity"]["modules"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("custom/fcitx_language"))
    );
    let waybar = crate::snapshot::jsonc(
        &fs::read_to_string(repo().join(".config/hypr/waybar/config")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        waybar["modules-right"],
        serde_json::json!([
            "group/vpn",
            "group/connectivity",
            "group/laptop",
            "group/status"
        ])
    );
    assert!(crate::packages::OFFICIAL.contains(&"gtk4-layer-shell"));
    let temp = tempfile::tempdir().unwrap();
    install(&repo(), temp.path(), true, false).unwrap();
    assert_eq!(
        fs::read(temp.path().join(".config/hypr/waybar/UserModules")).unwrap(),
        fs::read(repo().join(".config/hypr/waybar/UserModules")).unwrap()
    );
}

#[test]
fn zen_profile_detection_prefers_install_default_and_handles_missing_profiles() {
    let temp = tempfile::tempdir().unwrap();
    let target = temp.path();
    assert_eq!(crate::zen::detect_profile(target).unwrap(), None);

    let zen_root = target.join(".config/zen");
    let release = zen_root.join("22vjooeo.Default (release)");
    let secondary = zen_root.join("49cbk0sq.Default Profile");
    mkdir(&release).unwrap();
    mkdir(&secondary).unwrap();

    fs::write(
        zen_root.join("profiles.ini"),
        "\
[General]
StartWithLastProfile=1
Version=2

[Profile0]
Name=Default (release)
IsRelative=1
Path=22vjooeo.Default (release)

[Install15B76BAA26BA15E7]
Default=22vjooeo.Default (release)
Locked=1

[Profile1]
Name=Default Profile
IsRelative=1
Path=49cbk0sq.Default Profile
Default=1
",
    )
    .unwrap();
    fs::write(
        zen_root.join("installs.ini"),
        "\
[15B76BAA26BA15E7]
Default=22vjooeo.Default (release)
Locked=1
",
    )
    .unwrap();

    assert_eq!(crate::zen::detect_profile(target).unwrap(), Some(release));

    // Legacy Default=1 fallback when no [Install*] section or installs.ini exists
    fs::remove_file(zen_root.join("installs.ini")).unwrap();
    fs::write(
        zen_root.join("profiles.ini"),
        "\
[Profile0]
Name=Default Profile
IsRelative=1
Path=49cbk0sq.Default Profile
Default=1
",
    )
    .unwrap();
    assert_eq!(crate::zen::detect_profile(target).unwrap(), Some(secondary.clone()));

    // Uninitialized profile directory returns None gracefully
    fs::remove_dir_all(&secondary).unwrap();
    assert_eq!(crate::zen::detect_profile(target).unwrap(), None);
}

#[test]
fn zen_user_js_merge_preserves_existing_and_avoids_duplicates() {
    let managed = fs::read_to_string(repo().join(crate::zen::REPO_USER_JS)).unwrap();

    let created = crate::zen::merge_user_js("", &managed).unwrap();
    assert_eq!(created, managed);

    let existing = "\
// Existing custom preferences
// user_pref(\"toolkit.legacyUserProfileCustomizations.stylesheets\", false);
user_pref(\"browser.compactmode.show\", true);
user_pref(\"toolkit.legacyUserProfileCustomizations.stylesheets.extra\", false);
";
    let merged = crate::zen::merge_user_js(existing, &managed).unwrap();
    assert!(merged.contains("user_pref(\"browser.compactmode.show\", true);"));
    assert!(merged.contains("// user_pref(\"toolkit.legacyUserProfileCustomizations.stylesheets\", false);"));
    assert_eq!(
        merged
            .matches("user_pref(\"toolkit.legacyUserProfileCustomizations.stylesheets\", true);")
            .count(),
        1
    );

    // Repeat merge is byte-for-byte idempotent
    let repeat = crate::zen::merge_user_js(&merged, &managed).unwrap();
    assert_eq!(repeat, merged);

    // False and duplicate values are updated and deduplicated
    let dirty = "\
user_pref(\"toolkit.legacyUserProfileCustomizations.stylesheets\", false);
user_pref(\"dom.security.https_only_mode\", true);
user_pref('toolkit.legacyUserProfileCustomizations.stylesheets', false);
";
    let cleaned = crate::zen::merge_user_js(dirty, &managed).unwrap();
    assert!(cleaned.contains("user_pref(\"dom.security.https_only_mode\", true);"));
    assert_eq!(
        cleaned
            .matches("toolkit.legacyUserProfileCustomizations.stylesheets")
            .count(),
        1
    );
    assert!(
        cleaned.contains("user_pref(\"toolkit.legacyUserProfileCustomizations.stylesheets\", true);")
    );
}

#[test]
fn zen_install_creates_symlink_merges_user_js_backs_up_and_rolls_back() {
    let temp = tempfile::tempdir().unwrap();
    let target = temp.path();
    let zen_root = target.join(".config/zen");
    let profile = zen_root.join("abc123.Default (release)");
    mkdir(&profile).unwrap();
    fs::write(
        zen_root.join("profiles.ini"),
        "\
[Install123]
Default=abc123.Default (release)
Locked=1
",
    )
    .unwrap();
    fs::write(profile.join("prefs.js"), "user_pref(\"unrelated\", 1);\n").unwrap();

    // Existing symlinked userChrome.css pointing elsewhere, plus existing user.js
    let chrome = profile.join("chrome");
    mkdir(&chrome).unwrap();
    let old_css_target = temp.path().join("old.css");
    fs::write(&old_css_target, "/* old css */").unwrap();
    symlink(&old_css_target, chrome.join("userChrome.css")).unwrap();
    fs::write(
        profile.join("user.js"),
        "user_pref(\"browser.tabs.warnOnClose\", false);\n",
    )
    .unwrap();

    // Preview does not mutate
    install(&repo(), target, false, false).unwrap();
    assert_eq!(
        fs::read_link(chrome.join("userChrome.css")).unwrap(),
        old_css_target
    );

    // Apply backs up, symlinks userChrome.css, merges user.js, leaves prefs.js untouched
    let backup = install(&repo(), target, true, false).unwrap().unwrap();
    let repo_css = repo()
        .join(crate::zen::REPO_CHROME_CSS)
        .canonicalize()
        .unwrap();
    assert!(is_link(&chrome.join("userChrome.css")));
    assert_eq!(
        chrome.join("userChrome.css").canonicalize().unwrap(),
        repo_css
    );
    assert_eq!(
        fs::read_link(backup.join(".config/zen/abc123.Default (release)/chrome/userChrome.css"))
            .unwrap(),
        old_css_target
    );
    assert_eq!(
        fs::read_to_string(backup.join(".config/zen/abc123.Default (release)/user.js")).unwrap(),
        "user_pref(\"browser.tabs.warnOnClose\", false);\n"
    );
    let installed_user_js = fs::read_to_string(profile.join("user.js")).unwrap();
    assert!(installed_user_js.contains("user_pref(\"browser.tabs.warnOnClose\", false);"));
    assert_eq!(
        installed_user_js
            .matches("user_pref(\"toolkit.legacyUserProfileCustomizations.stylesheets\", true);")
            .count(),
        1
    );
    assert_eq!(
        fs::read_to_string(profile.join("prefs.js")).unwrap(),
        "user_pref(\"unrelated\", 1);\n"
    );

    // Repeat apply is idempotent and does not re-back-up unchanged Zen files
    let second_backup = install(&repo(), target, true, false).unwrap().unwrap();
    assert!(!exists(&second_backup.join(".config/zen/abc123.Default (release)/user.js")));
    assert!(!exists(
        &second_backup.join(".config/zen/abc123.Default (release)/chrome/userChrome.css")
    ));

    // Rollback restores original symlink and original user.js
    let journal: Vec<JournalEntry> = read_json(&backup.join("restore.json")).unwrap();
    rollback(target, &backup, &journal).unwrap();
    assert_eq!(
        fs::read_link(chrome.join("userChrome.css")).unwrap(),
        old_css_target
    );
    assert_eq!(
        fs::read_to_string(profile.join("user.js")).unwrap(),
        "user_pref(\"browser.tabs.warnOnClose\", false);\n"
    );
}

#[test]
fn zen_install_creates_missing_chrome_dir_and_handles_symlinked_user_js() {
    let temp = tempfile::tempdir().unwrap();
    let target = temp.path();
    let zen_root = target.join(".config/zen");
    let profile = zen_root.join("fresh.Default (release)");
    mkdir(&profile).unwrap();
    fs::write(
        zen_root.join("profiles.ini"),
        "[Profile0]\nPath=fresh.Default (release)\nIsRelative=1\nDefault=1\n",
    )
    .unwrap();
    let ext_user_js = temp.path().join("external-user.js");
    fs::write(&ext_user_js, "user_pref(\"custom.setting\", 42);\n").unwrap();
    symlink(&ext_user_js, profile.join("user.js")).unwrap();

    install(&repo(), target, true, false).unwrap();

    assert!(profile.join("chrome").is_dir());
    assert!(is_link(&profile.join("chrome/userChrome.css")));
    assert!(!is_link(&profile.join("user.js")));
    let user_js = fs::read_to_string(profile.join("user.js")).unwrap();
    assert!(user_js.contains("user_pref(\"custom.setting\", 42);"));
    assert!(user_js.contains("user_pref(\"toolkit.legacyUserProfileCustomizations.stylesheets\", true);"));
    // External symlink target was not mutated
    assert_eq!(
        fs::read_to_string(&ext_user_js).unwrap(),
        "user_pref(\"custom.setting\", 42);\n"
    );
}

#[test]
fn apply_thunar_preserves_nested_arrays_and_reads_saved_icon_size() {
    let mut sys = Fake::default();
    crate::thunar::apply(
        &repo().join(".config/xfce4/xfconf/xfce-perchannel-xml/thunar.xml"),
        &mut sys,
    )
    .unwrap();
    assert!(sys.commands.iter().any(|(cmd, args, _)| {
        cmd == "xfconf-query" && args[3] == "/shortcuts-icon-size" && args[6] == "string"
    }));

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("thunar.xml");
    fs::write(&file, r#"<channel name="thunar"><property name="view" type="empty">
        <property name="columns" type="array"><value type="string" value="A &amp; B"/>
        <value type="int" value="2"/></property></property></channel>"#).unwrap();
    sys.commands.clear();
    crate::thunar::apply(&file, &mut sys).unwrap();
    assert_eq!(sys.commands.len(), 1);
    assert_eq!(sys.commands[0].1, [
        "-c", "thunar", "-p", "/view/columns", "-n", "--force-array",
        "-t", "string", "-s", "A & B", "-t", "int", "-s", "2",
    ]);
}
