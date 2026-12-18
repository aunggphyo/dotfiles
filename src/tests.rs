use crate::{common::*, install::*, snapshot};
use std::{
    cell::Cell,
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
};

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    mkdir(&dir.path().join(".config/hypr/user_configs")).unwrap();
    let p = dir.path().join(".config/hypr/user_configs/monitors.lua");
    fs::write(&p, "home=@@DOTFILES_HOME@@\n").unwrap();
    let link = dir.path().join(".config/selected");
    symlink("hypr/user_configs/monitors.lua", &link).unwrap();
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
    let backup = install_force(&repo(), temp.path()).unwrap().unwrap();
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
        [
            std::env::current_exe().unwrap().to_str().unwrap(),
            "mirrors",
            "--install"
        ]
    );
    assert_eq!(sys.commands[0].2, Some(repo()));
    assert!(sys.commands[1].1.contains(&"reflector".into()));
    for package in [
        "docker",
        "docker-compose",
        "docker-buildx",
        "nvm",
        "bun",
        "zed",
    ] {
        assert!(sys.commands[1].1.iter().any(|arg| arg == package));
    }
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
fn capture_preserves_repository_snapshot_after_install() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    let output = temp.path().join("output");
    install(&repo(), &home, true, false).unwrap();
    mkdir(&output).unwrap();
    let manifest = fs::read(repo().join("snapshot.json")).unwrap();
    fs::write(output.join("snapshot.json"), &manifest).unwrap();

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
    for (path, _) in SSH_DESKTOP_FILES {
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

#[test]
fn installer_activates_only_applied_configuration_for_the_current_hyprland_session() {
    for apply in [false, true] {
        for current_home in [false, true] {
            for active_session in [false, true] {
                let mut system = Fake::default();
                activate_desktop(
                    apply,
                    current_home,
                    active_session,
                    Path::new("/home/test user/.local/bin/arch"),
                    &mut system,
                )
                .unwrap();
                if apply && current_home && active_session {
                    assert_eq!(
                        system.commands,
                        vec![
                            (
                                "systemctl".into(),
                                vec!["--user".into(), "daemon-reload".into()],
                                None
                            ),
                            (
                                "systemctl".into(),
                                vec![
                                    "--user".into(),
                                    "import-environment".into(),
                                    "WAYLAND_DISPLAY".into(),
                                    "HYPRLAND_INSTANCE_SIGNATURE".into(),
                                    "XDG_CURRENT_DESKTOP".into()
                                ],
                                None
                            ),
                            (
                                "systemctl".into(),
                                vec![
                                    "--user".into(),
                                    "enable".into(),
                                    "arch-notify.service".into()
                                ],
                                None
                            ),
                            (
                                "systemctl".into(),
                                vec![
                                    "--user".into(),
                                    "restart".into(),
                                    "arch-notify.service".into()
                                ],
                                None
                            ),
                            ("hyprctl".into(), vec!["reload".into()], None),
                            (
                                "/home/test user/.local/bin/arch".into(),
                                vec!["waybarstartup".into(), "--restart".into()],
                                None
                            ),
                        ]
                    );
                } else {
                    assert!(system.commands.is_empty());
                }
            }
        }
    }
}

#[test]
fn failed_daemon_upgrade_reports_installed_files_and_keeps_waybar_from_restarting() {
    struct FailingService {
        calls: Vec<String>,
    }
    impl System for FailingService {
        fn which(&self, _: &str) -> bool {
            true
        }
        fn is_arch(&self) -> bool {
            true
        }
        fn is_root(&self) -> Result<bool> {
            Ok(false)
        }
        fn run(&mut self, command: &str, args: &[String], _: Option<&Path>) -> Result<()> {
            self.calls.push(format!("{command} {}", args.join(" ")));
            if args.iter().any(|s| s == "restart") {
                fail("service failed")
            } else {
                Ok(())
            }
        }
    }
    let mut system = FailingService { calls: vec![] };
    let error = activate_desktop(
        true,
        true,
        true,
        Path::new("/home/user/.local/bin/arch"),
        &mut system,
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("Configuration was installed"));
    assert!(error.contains("notification service restart failed: service failed"));
    assert_eq!(system.calls.len(), 4);
    assert!(
        system
            .calls
            .last()
            .unwrap()
            .ends_with("restart arch-notify.service")
    );
}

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

#[test]
fn zen_profile_detection_prefers_install_default_and_handles_missing_profiles() {
    let temp = tempfile::tempdir().unwrap();
    let target = temp.path();
    assert_eq!(crate::install::zen::detect_profile(target).unwrap(), None);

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

    assert_eq!(crate::install::zen::detect_profile(target).unwrap(), Some(release));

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
    assert_eq!(crate::install::zen::detect_profile(target).unwrap(), Some(secondary.clone()));

    // Uninitialized profile directory returns None gracefully
    fs::remove_dir_all(&secondary).unwrap();
    assert_eq!(crate::install::zen::detect_profile(target).unwrap(), None);
}

#[test]
fn zen_user_js_merge_preserves_existing_and_avoids_duplicates() {
    let managed = fs::read_to_string(repo().join(crate::install::zen::REPO_USER_JS)).unwrap();

    let created = crate::install::zen::merge_user_js("", &managed).unwrap();
    assert_eq!(created, managed);

    let existing = "\
// Existing custom preferences
// user_pref(\"toolkit.legacyUserProfileCustomizations.stylesheets\", false);
user_pref(\"browser.compactmode.show\", true);
user_pref(\"toolkit.legacyUserProfileCustomizations.stylesheets.extra\", false);
";
    let merged = crate::install::zen::merge_user_js(existing, &managed).unwrap();
    assert!(merged.contains("user_pref(\"browser.compactmode.show\", true);"));
    assert!(merged.contains("// user_pref(\"toolkit.legacyUserProfileCustomizations.stylesheets\", false);"));
    assert_eq!(
        merged
            .matches("user_pref(\"toolkit.legacyUserProfileCustomizations.stylesheets\", true);")
            .count(),
        1
    );

    // Repeat merge is byte-for-byte idempotent
    let repeat = crate::install::zen::merge_user_js(&merged, &managed).unwrap();
    assert_eq!(repeat, merged);

    // False and duplicate values are updated and deduplicated
    let dirty = "\
user_pref(\"toolkit.legacyUserProfileCustomizations.stylesheets\", false);
user_pref(\"dom.security.https_only_mode\", true);
user_pref('toolkit.legacyUserProfileCustomizations.stylesheets', false);
";
    let cleaned = crate::install::zen::merge_user_js(dirty, &managed).unwrap();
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
        .join(crate::install::zen::REPO_CHROME_CSS)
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

    assert!(install(&repo(), target, true, false).unwrap().is_none());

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
