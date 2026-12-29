use super::*;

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
