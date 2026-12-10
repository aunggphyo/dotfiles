use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    process::{Command, Output},
};

fn run(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_arch"))
        .args(args)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_RUNTIME_DIR", home)
        .env("PATH", home.join("tools"))
        .env_remove("ARCH_REPO")
        .output()
        .unwrap()
}
fn script(home: &Path, name: &str, text: &str) {
    let path = home.join("tools").join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, format!("#!/bin/sh\n{text}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}
fn success(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn sddm_subcommand_previews_without_tools_and_escalates_with_exact_source() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    assert!(success(run(home, &["install", "--sddm", "--help"])).contains("--install-only"));
    let preview = success(run(home, &["install", "--sddm", "--dry-run"]));
    assert!(preview.contains("Would install"));
    assert!(preview.contains("Would back up and update /etc/sddm.conf"));
    let preview = success(run(
        home,
        &["install", "--sddm", "--install-only", "--dry-run"],
    ));
    assert!(!preview.contains("update /etc"));
    assert!(
        !run(home, &["install", "--sddm", "--invalid"])
            .status
            .success()
    );
    script(home, "id", "printf '1000\\n'");
    script(home, "sudo", "printf '%s\\n' \"$@\" > \"$HOME/sudo-args\"");
    success(run(home, &["install", "--sddm", "--install-only"]));
    let args = fs::read_to_string(home.join("sudo-args")).unwrap();
    let args: Vec<_> = args.lines().collect();
    assert_eq!(args[0], env!("CARGO_BIN_EXE_arch"));
    assert_eq!(&args[1..4], &["install", "--sddm", "--source"]);
    assert_eq!(
        args[4],
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(".config/sddm/theme")
            .to_str()
            .unwrap()
    );
    assert_eq!(args[5], "--install-only");
}

#[test]
fn install_flags_route_components_without_tools_and_reject_ambiguous_actions() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let help = success(run(home, &["--help"]));
    assert!(help.contains("├── install"));
    assert!(help.contains("│   ├── --sddm"));
    let install_help = success(run(home, &["install", "--help"]));
    for output in [&help, &install_help] {
        assert!(output.contains("--packages"));
        assert!(output.contains("--config"));
        assert!(!output.contains("--packages-only"));
        assert!(!output.contains("--config-only"));
    }
    for removed in ["--packages-only", "--config-only"] {
        assert!(!run(home, &["install", removed]).status.success());
    }
    for component in ["--sddm", "--binary", "--calendar"] {
        assert!(
            success(run(home, &["install", component, "--help"])).contains("Usage: arch install")
        );
    }
    assert!(success(run(home, &["install", "--binary"])).contains("Would install"));
    let preview = success(run(home, &["install", "--dry-run", "--sddm"]));
    assert_eq!(
        preview,
        success(run(home, &["install", "sddm", "--dry-run"]))
    );
    for args in [
        &["install", "--sddm", "--binary"][..],
        &["install", "--calendar", "--calendar"][..],
        &["install", "--binary", "--config"][..],
    ] {
        assert!(!run(home, args).status.success());
    }
    assert!(!home.join(".local").exists());
}

#[test]
fn clean_scopes_are_independent_and_default_removes_both() {
    for scope in [None, Some("--backups"), Some("--build")] {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let state = home.join(".local/state/arch");
        let backups = state.join("backups/binary-old");
        fs::create_dir_all(&backups).unwrap();
        fs::write(backups.join("arch"), "previous binary").unwrap();
        fs::write(state.join("settings.json"), "user settings").unwrap();
        script(
            home,
            "cargo",
            "printf '%s\\n' \"$@\" > \"$HOME/cargo-args\"",
        );
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_arch"));
        cmd.arg("clean")
            .env("HOME", home)
            .env("PATH", home.join("tools"))
            .env("ARCH_REPO", home);
        if let Some(scope) = scope {
            cmd.arg(scope);
        }
        success(cmd.output().unwrap());
        assert_eq!(backups.exists(), scope == Some("--build"));
        assert_eq!(home.join("cargo-args").exists(), scope != Some("--backups"));
        if scope != Some("--backups") {
            assert_eq!(
                fs::read_to_string(home.join("cargo-args")).unwrap(),
                "clean\n"
            );
        }
        assert_eq!(
            fs::read_to_string(state.join("settings.json")).unwrap(),
            "user settings"
        );
    }
}

#[test]
fn clean_preview_errors_and_symlink_guard_do_not_delete_files() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let backups = home.join(".local/state/arch/backups");
    fs::create_dir_all(&backups).unwrap();
    fs::write(backups.join("saved"), "keep").unwrap();
    let preview = success(run(home, &["clean", "--dry-run"]));
    assert!(preview.contains("Would remove"));
    assert!(preview.contains("Would run cargo clean"));
    assert!(!run(home, &["clean", "--invalid"]).status.success());
    assert!(backups.join("saved").exists());
    script(home, "cargo", "exit 7");
    assert!(!run(home, &["clean", "--build"]).status.success());
    assert!(backups.join("saved").exists());
    let outside = home.join("outside");
    fs::rename(&backups, &outside).unwrap();
    symlink(&outside, &backups).unwrap();
    assert!(!run(home, &["clean", "--backups"]).status.success());
    assert!(outside.join("saved").exists());
}

#[test]
fn installs_atomically_and_preserves_previous_binary_and_unrelated_files() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    success(run(home, &["install-binary"]));
    assert!(!home.join(".local").exists());
    let binary = home.join(".local/bin/arch");
    fs::create_dir_all(binary.parent().unwrap()).unwrap();
    fs::write(&binary, "previous").unwrap();
    fs::write(home.join("unrelated"), "keep").unwrap();
    success(run(home, &["install-binary", "--apply"]));
    let backups: Vec<_> = fs::read_dir(home.join(".local/state/arch/backups"))
        .unwrap()
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(
        fs::read_to_string(backups[0].as_ref().unwrap().path().join("arch")).unwrap(),
        "previous"
    );
    assert_eq!(fs::read_to_string(home.join("unrelated")).unwrap(), "keep");
    assert_ne!(
        fs::metadata(&binary).unwrap().permissions().mode() & 0o111,
        0
    );
    assert_eq!(
        success(Command::new(binary).arg("--version").output().unwrap()).trim(),
        "arch 0.1.0"
    );
}

#[test]
fn binary_install_rejects_parent_symlinks() {
    let home = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    symlink(elsewhere.path(), home.path().join(".local")).unwrap();
    assert!(
        !run(home.path(), &["install-binary", "--apply"])
            .status
            .success()
    );
    assert!(fs::read_dir(elsewhere.path()).unwrap().next().is_none());
}

#[test]
fn brightness_help_and_validation_need_no_external_tools() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let help = success(run(home, &["brightness", "--help"]));
    for flag in ["--set", "--inc [STEP]", "--dec [STEP]", "--list", "--json"] {
        assert!(help.contains(flag));
    }
    assert!(success(run(home, &["run", "brightness", "--help"])).contains("--set"));
    for args in [
        vec!["brightness", "invalid"],
        vec!["brightness", "--set", "101"],
        vec!["brightness", "--inc", "0"],
        vec!["brightness", "--dec", "-1"],
    ] {
        assert!(!run(home, &args).status.success());
    }
}

#[test]
fn volume_handles_pamixer_false_status_and_precise_boost_arguments() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    script(
        home,
        "pamixer",
        "case \"$*\" in\n  *--get-mute*) echo false; exit 1;;\n  *--get-volume*) echo 42;;\n  *) printf '%s\\n' \"$*\" > \"$HOME/request\";;\nesac",
    );
    assert_eq!(success(run(home, &["volume", "get"])).trim(), "42 %");
    success(run(home, &["volume", "inc-precise"]));
    assert_eq!(
        fs::read_to_string(home.join("request")).unwrap().trim(),
        "-i 1 --allow-boost --set-limit 150"
    );
    success(run(home, &["volume", "toggle-mic"]));
    assert_eq!(
        fs::read_to_string(home.join("request")).unwrap().trim(),
        "--default-source -m"
    );
    script(home, "pamixer", "echo broken; exit 2");
    assert!(!run(home, &["volume", "inc"]).status.success());
}

#[test]
fn legacy_run_dispatches_native_commands_and_rejects_custom_shell_files() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let scripts = home.join(".config/hypr/scripts");
    fs::create_dir_all(&scripts).unwrap();
    fs::write(scripts.join("example.sh"), "exit 7").unwrap();
    assert!(success(run(home, &["run"])).contains("brightness"));
    assert!(!run(home, &["run", "example"]).status.success());
    assert!(!run(home, &["run", "../example"]).status.success());
    assert!(success(run(home, &["run", "touchpad", "--help"])).contains("Implementation: Rust"));
}

#[test]
fn complete_catalog_help_is_side_effect_free_even_without_desktop_tools() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let catalog: serde_json::Value =
        serde_json::from_str(&success(run(home, &["commands", "--json"]))).unwrap();
    let entries = catalog.as_array().unwrap();
    assert_eq!(entries.len(), 85);
    for entry in entries {
        let name = entry["name"].as_str().unwrap();
        let help = success(run(home, &[name, "--help"]));
        assert!(
            help.contains(&format!("Usage: arch {name}")),
            "{name}: {help}"
        );
    }
    assert!(fs::read_dir(home).unwrap().next().is_none());
}

#[test]
fn unavailable_overview_reports_failure_without_launching_a_legacy_shell() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    script(home, "qs", "exit 1");
    script(home, "ags", ": > \"$HOME/legacy-overview-started\"");
    let result = run(home, &["overviewtoggle"]);
    assert!(!result.status.success());
    assert!(!home.join("legacy-overview-started").exists());
}

fn rfkill_mock(home: &Path) {
    script(
        home,
        "rfkill",
        r#"
if [ "$1" = --json ]; then
    state=unblocked
    hard=unblocked
    [ ! -f "$HOME/radio-state" ] || read -r state < "$HOME/radio-state"
    [ ! -f "$HOME/radio-hard" ] || read -r hard < "$HOME/radio-hard"
    printf '{"rfkilldevices":[{"type":"bluetooth","soft":"blocked","hard":"unblocked"},{"type":"wlan","soft":"%s","hard":"%s"}]}' "$state" "$hard"
else
    printf '%s\n' "$*" >> "$HOME/radio-requests"
    case "$*" in
        'block wifi') echo blocked > "$HOME/radio-state";;
        'unblock wifi') echo unblocked > "$HOME/radio-state";;
        *) exit 9;;
    esac
fi
"#,
    );
}

#[test]
fn airplane_actions_are_explicit_idempotent_and_do_not_target_bluetooth() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    rfkill_mock(home);
    assert_eq!(
        success(run(home, &["airplanemode", "--status"])).trim(),
        "off"
    );
    assert!(!home.join("radio-requests").exists());
    assert_eq!(success(run(home, &["airplanemode", "--on"])).trim(), "on");
    assert_eq!(success(run(home, &["airplanemode", "--on"])).trim(), "on");
    assert_eq!(
        success(run(home, &["airplanemode", "--toggle"])).trim(),
        "off"
    );
    assert_eq!(success(run(home, &["airplanemode", "--off"])).trim(), "off");
    assert_eq!(success(run(home, &["airplanemode"])).trim(), "on");
    assert_eq!(
        fs::read_to_string(home.join("radio-requests")).unwrap(),
        "block wifi\nblock wifi\nunblock wifi\nunblock wifi\nblock wifi\n"
    );
    assert!(
        !run(home, &["airplanemode", "--on", "--off"])
            .status
            .success()
    );
    assert!(!run(home, &["airplanemode", "--invalid"]).status.success());
    assert_eq!(
        fs::read_to_string(home.join("radio-requests"))
            .unwrap()
            .lines()
            .count(),
        5
    );
}

#[test]
fn airplane_errors_do_not_report_success_or_mutate_without_valid_state() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    script(home, "rfkill", "printf '%s' '{\"rfkilldevices\":[]}'");
    assert!(!run(home, &["airplanemode", "--on"]).status.success());
    assert!(!home.join("radio-requests").exists());
    rfkill_mock(home);
    fs::write(home.join("radio-hard"), "blocked\n").unwrap();
    assert_eq!(
        success(run(home, &["airplanemode", "--status"])).trim(),
        "hardware-blocked"
    );
    let result = run(home, &["airplanemode", "--off"]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("hardware-blocked"));
    script(home, "rfkill", "echo failed >&2; exit 4");
    let previous = fs::read(home.join("radio-requests")).unwrap();
    assert!(!run(home, &["airplanemode", "--toggle"]).status.success());
    assert_eq!(fs::read(home.join("radio-requests")).unwrap(), previous);
}

#[test]
fn native_launcher_passes_configured_arguments_without_shell_interpolation() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    script(
        home,
        "fake-terminal",
        "printf '%s\\n' \"$@\" > \"$HOME/request\"",
    );
    success(run(
        home,
        &[
            "launchterminal",
            "fake-terminal --title 'space ; literal $value'",
        ],
    ));
    assert_eq!(
        fs::read_to_string(home.join("request")).unwrap(),
        "--title\nspace ; literal $value\n"
    );
}

#[test]
fn commands_include_helpers_outside_hypr_and_libraries_are_explicit() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    for name in [
        "apply-whitesur",
        "updatemirrors",
        "build-media-progress",
        "rainbowborders-backup",
    ] {
        assert!(success(run(home, &[name, "--help"])).contains("Usage: arch"));
    }
    for retired in [
        "hypripc",
        "lib-display-store",
        "wallpapercmd",
        "weather-fallback",
    ] {
        assert!(!run(home, &[retired]).status.success());
    }
}

#[test]
fn touchpad_explicit_actions_preserve_state_when_the_backend_fails() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    fs::create_dir_all(home.join("tools")).unwrap();
    symlink("/bin/bash", home.join("tools/bash")).unwrap();
    script(
        home,
        "hyprctl",
        "printf '%s\\n' \"$*\" >> \"$HOME/touchpad-requests\"",
    );
    let touchpad = |action: &str| {
        Command::new(env!("CARGO_BIN_EXE_arch"))
            .args(["touchpad", action])
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_RUNTIME_DIR", home)
            .env("PATH", home.join("tools"))
            .env("TOUCHPAD_DEVICE", "test-touchpad")
            .env_remove("ARCH_REPO")
            .output()
            .unwrap()
    };
    success(touchpad("--off"));
    assert_eq!(
        fs::read_to_string(home.join("touchpad.status"))
            .unwrap()
            .trim(),
        "false"
    );
    assert_eq!(success(touchpad("--status")).trim(), "off");
    success(touchpad("--on"));
    assert_eq!(
        fs::read_to_string(home.join("touchpad.status"))
            .unwrap()
            .trim(),
        "true"
    );
    assert!(
        fs::read_to_string(home.join("touchpad-requests"))
            .unwrap()
            .contains("enabled = true")
    );
    script(home, "hyprctl", "exit 5");
    assert!(!touchpad("--off").status.success());
    assert_eq!(
        fs::read_to_string(home.join("touchpad.status"))
            .unwrap()
            .trim(),
        "true"
    );
}

#[test]
fn fingerprint_routes_actions_to_fprintd_with_explicit_user_and_finger_scope() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    script(home, "id", "printf 'desktop-user\\n'");
    for name in [
        "fprintd-list",
        "fprintd-enroll",
        "fprintd-verify",
        "fprintd-delete",
    ] {
        script(
            home,
            name,
            &format!("printf '%s\\n' '{name}' \"$@\" > \"$HOME/fingerprint-request\""),
        );
    }
    for (args, expected) in [
        (vec![], vec!["fprintd-list", "desktop-user"]),
        (
            vec!["--list", "--user", "alice"],
            vec!["fprintd-list", "alice"],
        ),
        (
            vec!["--register"],
            vec!["fprintd-enroll", "-f", "right-index-finger", "desktop-user"],
        ),
        (
            vec!["--enroll", "--finger", "left-thumb", "--user", "alice"],
            vec!["fprintd-enroll", "-f", "left-thumb", "alice"],
        ),
        (vec!["--verify"], vec!["fprintd-verify", "desktop-user"]),
        (
            vec!["--verify", "--finger", "left-thumb"],
            vec!["fprintd-verify", "-f", "left-thumb", "desktop-user"],
        ),
        (
            vec!["--delete", "--finger", "left-thumb"],
            vec!["fprintd-delete", "desktop-user", "-f", "left-thumb"],
        ),
        (
            vec!["--delete", "--all", "--user", "alice"],
            vec!["fprintd-delete", "alice"],
        ),
    ] {
        let mut command = vec!["fingerprint"];
        command.extend(args);
        success(run(home, &command));
        assert_eq!(
            fs::read_to_string(home.join("fingerprint-request")).unwrap(),
            expected.join("\n") + "\n"
        );
    }
    script(home, "fprintd-verify", "exit 7");
    let failed = run(home, &["fingerprint", "--verify"]);
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("fprintd-verify failed"));
}

#[test]
fn fingerprint_rejects_ambiguous_or_unscoped_actions_before_touching_the_reader() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let fingers = success(run(home, &["fingerprint", "--fingers"]));
    assert_eq!(fingers.lines().count(), 10);
    assert!(fingers.contains("right-index-finger"));
    assert!(success(run(home, &["fingerprint", "--help"])).contains("--register"));
    for args in [
        vec!["--delete"],
        vec!["--delete", "--all", "--finger", "left-thumb"],
        vec!["--register", "--verify"],
        vec!["--verify", "--all"],
        vec!["--finger", "left-thumb"],
        vec!["--register", "--finger", "invalid"],
        vec!["--register", "--finger"],
        vec!["--list", "--user"],
        vec!["--list", "--user", "--delete"],
        vec!["--list", "--user", "alice;id"],
        vec!["--list", "--user", "alice", "--user", "bob"],
        vec!["--fingers", "--user", "alice"],
        vec!["--unknown"],
    ] {
        let mut command = vec!["fingerprint"];
        command.extend(args);
        assert!(!run(home, &command).status.success(), "{command:?}");
    }
    assert!(fs::read_dir(home).unwrap().next().is_none());
    script(home, "id", "printf 'desktop-user\\n'");
    let missing = run(home, &["fingerprint", "--register"]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("install fprintd"));
}

#[test]
fn application_launcher_reuses_ready_instance_instead_of_restarting_quickshell() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    script(
        home,
        "qs",
        r#"printf '%s\n' "$*" >> "$HOME/launcher-calls"
case "$1" in
    ipc) [ -f "$HOME/launcher-ready" ];;
    kill) exit 1;;
    -d) : > "$HOME/launcher-ready";;
    *) exit 2;;
esac"#,
    );
    script(home, "pgrep", "exit 1");
    success(run(home, &["rofilauncher"]));
    success(run(home, &["rofilauncher"]));
    let calls = fs::read_to_string(home.join("launcher-calls")).unwrap();
    let path = home.join(".config/quickshell/app_launcher/shell.qml");
    let path = path.display();
    assert_eq!(
        calls.lines().collect::<Vec<_>>(),
        [
            format!("ipc -p {path} call launcher toggle"),
            format!("kill -p {path}"),
            format!("-d -n -p {path}"),
            format!("ipc -p {path} call launcher toggle"),
        ]
    );
}
