use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    process::{Command, Output},
};

fn command(home: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_arch"));
    command
        .args(args)
        .env("HOME", home)
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}/no-test-bus", home.display()),
        )
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_STATE_HOME", home.join(".local/state"))
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("XDG_RUNTIME_DIR", home)
        .env("SHELL", "/bin/zsh")
        .env_remove("HISTFILE")
        .env_remove("ZDOTDIR")
        .env_remove("fish_history")
        .env_remove("CLIPHIST_DB_PATH")
        .env_remove("CARGO_HOME")
        .env("PATH", home.join("tools"))
        .env("ARCH_RFKILL_SYSFS", home.join("radios"))
        .env("ARCH_RFKILL_DEVICE", home.join("device"))
        .env("ARCH_SDDM_ROOT", home)
        .env_remove("ARCH_REPO");
    command
}
fn run(home: &Path, args: &[&str]) -> Output {
    command(home, args).output().unwrap()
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
        assert!(output.contains("--overwrite"));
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
        &["install", "--packages", "--overwrite"][..],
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
        let calendar_backup = home.join(".config/hypr/calendar-backups/run-1");
        let zsh_backup = home.join(".zshrc.arch-backup.1234");
        let zsh_theme_backup = home.join(".zshrc.arch-theme-backup");
        let sddm_backup = home.join("usr/share/sddm/themes/.eclipse-backup-abc");
        let sddm_keep = home.join("usr/share/sddm/themes/eclipse-mountain");
        let sddm_conf_backup = home.join("etc/sddm.conf.eclipse-backup.xyz");
        let sddm_conf_keep = home.join("etc/sddm.conf");
        fs::create_dir_all(&backups).unwrap();
        fs::create_dir_all(&calendar_backup).unwrap();
        fs::create_dir_all(&sddm_backup).unwrap();
        fs::create_dir_all(&sddm_keep).unwrap();
        fs::create_dir_all(sddm_conf_backup.parent().unwrap()).unwrap();
        fs::write(backups.join("arch"), "previous binary").unwrap();
        fs::write(calendar_backup.join("modules"), "old").unwrap();
        fs::write(&zsh_backup, "old zshrc").unwrap();
        fs::write(&zsh_theme_backup, "old theme").unwrap();
        fs::write(home.join(".zshrc"), "active zshrc").unwrap();
        fs::write(&sddm_conf_backup, "old sddm").unwrap();
        fs::write(&sddm_conf_keep, "active sddm").unwrap();
        fs::write(state.join("settings.json"), "user settings").unwrap();
        script(
            home,
            "cargo",
            "printf '%s\\n' \"$@\" > \"$HOME/cargo-args\"",
        );
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_arch"));
        cmd.arg("clean-dev")
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("PATH", home.join("tools"))
            .env("ARCH_RFKILL_SYSFS", home.join("radios"))
            .env("ARCH_RFKILL_DEVICE", home.join("device"))
            .env("ARCH_SDDM_ROOT", home)
            .env("ARCH_REPO", home);
        if let Some(scope) = scope {
            cmd.arg(scope);
        }
        success(cmd.output().unwrap());
        assert_eq!(backups.exists(), scope == Some("--build"));
        assert_eq!(calendar_backup.exists(), scope == Some("--build"));
        assert_eq!(zsh_backup.exists(), scope == Some("--build"));
        assert_eq!(zsh_theme_backup.exists(), scope == Some("--build"));
        assert_eq!(sddm_backup.exists(), scope == Some("--build"));
        assert_eq!(sddm_conf_backup.exists(), scope == Some("--build"));
        assert!(home.join(".zshrc").exists());
        assert!(sddm_keep.exists());
        assert!(sddm_conf_keep.exists());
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
    let preview = success(run(home, &["clean-dev", "--dry-run"]));
    assert!(preview.contains("Would remove"));
    assert!(preview.contains("Would run cargo clean"));
    assert!(!run(home, &["clean-dev", "--invalid"]).status.success());
    assert!(backups.join("saved").exists());
    script(home, "cargo", "exit 7");
    assert!(!run(home, &["clean-dev", "--build"]).status.success());
    assert!(backups.join("saved").exists());
    let outside = home.join("outside");
    fs::rename(&backups, &outside).unwrap();
    symlink(&outside, &backups).unwrap();
    assert!(!run(home, &["clean-dev", "--backups"]).status.success());
    assert!(outside.join("saved").exists());
}

#[test]
fn clean_maintenance_previews_and_runs_only_explicitly_confirmed_scopes() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let backup = home.join(".local/state/arch/backups/saved");
    let calendar = home.join(".config/calendar-backups/stamp");
    let sddm = home.join("usr/share/sddm/themes/.eclipse-backup-fixture");
    fs::create_dir_all(backup.parent().unwrap()).unwrap();
    fs::create_dir_all(&calendar).unwrap();
    fs::create_dir_all(&sddm).unwrap();
    fs::write(&backup, "backup").unwrap();
    script(
        home,
        "cargo",
        "printf '%s\\n' \"$@\" > \"$HOME/cargo-args\"",
    );
    let preview = success(run(home, &["clean", "--backups", "--build", "--dry-run"]));
    assert!(preview.contains("Would run cargo clean"));
    assert!(preview.contains("calendar-backups"));
    assert!(
        !run(home, &["clean", "--backups", "--build"])
            .status
            .success()
    );
    assert!(backup.exists() && calendar.exists());
    assert!(!home.join("cargo-args").exists());
    success(run(home, &["clean", "--build", "--yes"]));
    assert_eq!(
        fs::read_to_string(home.join("cargo-args")).unwrap(),
        "clean\n"
    );
    assert!(backup.exists());
    success(run(home, &["clean", "--backups", "--yes"]));
    assert!(!backup.exists() && !calendar.exists());
    assert!(sddm.exists());
}

#[test]
fn clean_package_caches_resolve_native_paths_and_keep_required_cargo_versions() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let cargo = home.join(".cargo");
    let registry = cargo.join("registry/cache/index.crates.io-test");
    let project = home.join("Projects/app");
    for dir in [
        registry.clone(),
        project.clone(),
        cargo.join("bin"),
        home.join("custom-npm/_cacache"),
        home.join("custom-pnpm/v10/files"),
        home.join("custom-bun/pkg@1.0.0"),
        home.join("custom-yarn/v6"),
        home.join("custom-go/cache/download"),
        home.join("custom-go-build/ab"),
        home.join("custom-go-build/fuzz"),
    ] {
        fs::create_dir_all(dir).unwrap();
    }
    for version in ["1.0.0", "2.0.0", "3.0.0", "4.0.0-beta.1"] {
        fs::write(
            registry.join(format!("example-{version}.crate")),
            b"\x1f\x8bfixture",
        )
        .unwrap();
    }
    let extracted = cargo.join("registry/src/index.crates.io-test/example-2.0.0");
    fs::create_dir_all(&extracted).unwrap();
    fs::write(extracted.join(".cargo-ok"), r#"{"v":1}"#).unwrap();
    fs::write(extracted.join("lib.rs"), "cached package source").unwrap();
    fs::write(
        project.join("Cargo.toml"),
        "[package]\nname='app'\nversion='0.1.0'",
    )
    .unwrap();
    fs::write(
        project.join("Cargo.lock"),
        "[[package]]\nname='example'\nversion='1.0.0'",
    )
    .unwrap();
    fs::write(cargo.join("bin/tool"), "installed").unwrap();
    fs::write(cargo.join("credentials.toml"), "credential fixture").unwrap();
    fs::write(cargo.join(".global-cache"), "tracker fixture").unwrap();
    for file in [
        "custom-npm/_cacache/file",
        "custom-pnpm/v10/files/file",
        "custom-yarn/v6/file",
        "custom-go/cache/download/file",
    ] {
        fs::write(home.join(file), "data").unwrap();
    }
    fs::write(home.join("custom-bun/pkg@1.0.0/package.json"), "{}").unwrap();
    fs::write(
        home.join("custom-go-build/README"),
        "This directory holds cached build artifacts from the Go build system.",
    )
    .unwrap();
    fs::write(home.join("custom-go-build/ab/fixture"), "data").unwrap();
    fs::write(home.join("custom-go-build/testexpire.txt"), "0").unwrap();
    fs::write(home.join("custom-go-build/fuzz/fixture"), "data").unwrap();
    script(home, "cargo", "exit 0");
    script(
        home,
        "go",
        r#"
case "$*" in
  'env GOCACHE') printf '%s/custom-go-build\n' "$HOME";;
  'env GOMODCACHE') printf '%s/custom-go\n' "$HOME";;
  *) printf '%s\n' "$*" >> "$HOME/go-command";;
esac
"#,
    );
    script(
        home,
        "bun",
        r#"
if [ "$*" = 'pm cache' ]; then
  printf '%s/custom-bun\n' "$HOME"
else
  [ "$BUN_INSTALL_CACHE_DIR" = "$HOME/custom-bun" ] || exit 2
  printf '%s\n' "$*" > "$HOME/bun-command"
fi
"#,
    );
    script(
        home,
        "npm",
        r#"
if [ "$*" = 'config get cache' ]; then
  printf '%s/custom-npm\n' "$HOME"
else
  [ "$npm_config_cache" = "$HOME/custom-npm" ] || exit 2
  printf '%s\n' "$*" > "$HOME/npm-command"
fi
"#,
    );
    script(
        home,
        "pnpm",
        r#"
if [ "$*" = 'store path' ]; then
  printf '%s/v10\n' "${npm_config_store_dir:-$HOME/custom-pnpm}"
else
  [ "$npm_config_store_dir" = "$HOME/custom-pnpm" ] || exit 2
  printf '%s\n' "$*" > "$HOME/pnpm-command"
fi
"#,
    );
    script(
        home,
        "yarn",
        r#"
case "$*" in
  '--version') printf '1.22.22\n';;
  'cache dir') printf '%s/custom-yarn/v6\n' "$HOME";;
  *) [ "$YARN_CACHE_FOLDER" = "$HOME/custom-yarn" ] || exit 2
     printf '%s\n' "$*" > "$HOME/yarn-command";;
esac
"#,
    );
    let menu = success(run(home, &["__clean-sizes"]));
    let amount = |label: &str| {
        menu.lines()
            .filter_map(|line| line.split_once('\t'))
            .find(|(name, _)| name.trim_end() == label)
            .unwrap()
            .1
            .trim()
    };
    assert_eq!(amount("pnpm unused store"), "Unknown");
    assert_eq!(amount("Thumbnail cache"), "0 B");
    assert!(amount("Package caches").starts_with("≥ "), "{menu}");
    assert!(amount("npm cache").ends_with("KiB"), "{menu}");
    assert!(!home.join("pnpm-command").exists());
    assert!(!menu.contains("Scanning"));
    let preview = success(run(home, &["clean", "--package-caches", "--dry-run"]));
    for target in [
        "example-2.0.0.crate",
        "custom-go",
        "custom-bun",
        "custom-npm/_cacache",
        "custom-pnpm/v10",
        "custom-yarn/v6",
    ] {
        assert!(preview.contains(target), "missing {target}: {preview}");
    }
    assert!(!preview.contains("example-1.0.0.crate"));
    assert!(!preview.contains("example-3.0.0.crate"));
    assert!(!cargo.join(".package-cache").exists());
    assert!(!run(home, &["clean", "--package-caches"]).status.success());
    let lock = fs::File::create(cargo.join(".package-cache-mutate")).unwrap();
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::LockShared).unwrap();
    let busy = run(home, &["clean", "--rust-cache", "--yes"]);
    assert!(!busy.status.success());
    assert!(String::from_utf8_lossy(&busy.stdout).contains("Cannot lock Cargo's cache"));
    assert!(registry.join("example-2.0.0.crate").exists());
    drop(lock);

    let build_preview = success(run(home, &["clean", "--go-build", "--dry-run"]));
    assert!(build_preview.contains("custom-go-build/ab"));
    assert!(!build_preview.contains("custom-go-build/fuzz"));
    success(run(
        home,
        &["clean", "--package-caches", "--go-cache", "--yes"],
    ));
    for (tool, args) in [
        (
            "go",
            "clean -modcache\nclean -testcache\nclean -cache\nclean -fuzzcache\n",
        ),
        ("bun", "pm cache rm\n"),
        ("npm", "cache clean --force\n"),
        ("pnpm", "store prune\n"),
        ("yarn", "cache clean\n"),
    ] {
        assert_eq!(
            fs::read_to_string(home.join(format!("{tool}-command"))).unwrap(),
            args
        );
    }
    assert!(!registry.join("example-2.0.0.crate").exists());
    assert!(!extracted.exists());
    for version in ["1.0.0", "3.0.0", "4.0.0-beta.1"] {
        assert!(registry.join(format!("example-{version}.crate")).exists());
    }
    assert!(project.join("Cargo.lock").exists());
    for file in ["bin/tool", "credentials.toml", ".global-cache"] {
        assert!(cargo.join(file).exists());
    }
    script(home, "bun", "printf '%s\n' \"$HOME\"");
    let partial = run(home, &["clean", "--bun-cache", "--yarn-cache", "--yes"]);
    assert!(!partial.status.success());
    assert!(String::from_utf8_lossy(&partial.stdout).contains("Refusing to clean Bun"));
    assert!(cargo.join("bin/tool").exists());
}

#[test]
fn clean_project_scopes_confine_roots_and_count_overlapping_dependencies_once() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    let outside = temp.path().join("outside");
    let root = home.join("Projects");
    let first = root.join("work space");
    let second_root = home.join("OtherProjects");
    for dir in [
        first.join("node_modules"),
        first.join("node_modules/.bin"),
        first.join("node_modules/package/node_modules"),
        first.join("node_modules/.vite/deps"),
        first.join("packages/child/node_modules"),
        first.join("next-output"),
        first.join("symlink"),
        second_root.join("app/node_modules"),
        home.join(".local/lib/node_modules"),
        outside.join("project/node_modules"),
    ] {
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("fixture"), vec![0; 4096]).unwrap();
    }
    fs::write(first.join("package.json"), "{}").unwrap();
    fs::write(
        first.join("next.config.js"),
        "export default { distDir: 'next-output' };",
    )
    .unwrap();
    fs::write(first.join("next-output/build-manifest.json"), "{}").unwrap();
    fs::write(first.join("node_modules/.vite/deps/_metadata.json"), "{}").unwrap();
    fs::write(second_root.join("app/package.json"), "{}").unwrap();
    fs::write(first.join("package-lock.json"), "lockfile").unwrap();
    symlink(&outside, root.join("linked")).unwrap();
    symlink(
        outside.join("project/node_modules"),
        first.join("symlink/node_modules"),
    )
    .unwrap();
    symlink(
        outside.join("project"),
        first.join("node_modules/.bin/linked"),
    )
    .unwrap();
    fs::hard_link(
        first.join("node_modules/fixture"),
        outside.join("outside-hardlink"),
    )
    .unwrap();

    let preview = success(run(&home, &["clean", "--node-modules", "--dry-run"]));
    assert!(preview.contains("2 entries"));
    assert!(!preview.contains(".local/lib"));
    assert!(!preview.contains("symlink/node_modules"));
    assert!(!preview.contains("package/node_modules"));
    let estimate = |flags: &[&str]| {
        let mut args = vec!["clean", "--dry-run"];
        args.extend(flags);
        let preview = success(run(&home, &args));
        preview.lines().last().unwrap().to_owned()
    };
    assert_eq!(
        estimate(&["--node-modules"]),
        estimate(&["--node-modules", "--vite-cache"])
    );
    assert!(
        !run(&home, &["clean", "--node-modules", "--yes"])
            .status
            .success()
    );
    let file = first.join("node_modules/fixture");
    let bytes = |line: String| {
        line.split_whitespace()
            .nth_back(1)
            .unwrap()
            .parse::<u64>()
            .unwrap()
    };
    let with_link = bytes(estimate(&["--node-modules"]));
    fs::remove_file(outside.join("outside-hardlink")).unwrap();
    let without_link = bytes(estimate(&["--node-modules"]));
    use std::os::unix::fs::MetadataExt;
    assert_eq!(
        without_link - with_link,
        file.metadata().unwrap().blocks() * 512
    );
    fs::hard_link(&file, outside.join("outside-hardlink")).unwrap();
    assert!(first.join("node_modules").exists());
    let executed = success(run(
        &home,
        &[
            "clean",
            "--node-modules",
            "--vite-cache",
            "--next-cache",
            "--root",
            root.to_str().unwrap(),
            "--root",
            first.to_str().unwrap(),
            "--root",
            second_root.to_str().unwrap(),
            "--yes",
            "--confirm-projects",
        ],
    ));
    assert!(executed.contains("3 entries"));
    assert!(!first.join("node_modules").exists());
    assert!(!first.join("packages/child/node_modules").exists());
    assert!(!first.join("next-output").exists());
    assert!(!second_root.join("app/node_modules").exists());
    assert!(first.join("next.config.js").exists());
    assert!(first.join("package-lock.json").exists());
    assert!(home.join(".local/lib/node_modules/fixture").exists());
    assert!(outside.join("project/node_modules/fixture").exists());
    assert!(outside.join("outside-hardlink").exists());
    assert!(first.join("symlink/node_modules").is_symlink());
    for unsafe_root in [root.join("linked"), outside.clone()] {
        assert!(
            !run(
                &home,
                &[
                    "clean",
                    "--node-modules",
                    "--root",
                    unsafe_root.to_str().unwrap(),
                    "--yes",
                    "--confirm-projects"
                ]
            )
            .status
            .success()
        );
    }
}

#[test]
fn clean_pacman_retains_latest_and_installed_versions() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let cache = home.join("pacman-cache");
    fs::create_dir(&cache).unwrap();
    for version in [1, 2, 3] {
        fs::write(
            cache.join(format!("example-{version}-1-any.pkg.tar.zst")),
            "archive",
        )
        .unwrap();
    }
    script(
        home,
        "pacman",
        r#"
if [ "$1" = -Q ]; then
    printf 'example 2-1\n'
else
    shift 2
    for path in "$@"; do
        version=${path##*/example-}
        printf 'example %s\n' "${version%-any.pkg.tar.zst}"
    done
fi
"#,
    );
    script(home, "pacman-conf", "printf '%s/pacman-cache\n' \"$HOME\"");
    script(
        home,
        "vercmp",
        r#"
left=${1%%-*}
right=${2%%-*}
if [ "$left" -gt "$right" ]; then
  printf '1\n'
elif [ "$left" -lt "$right" ]; then
  printf '%s\n' -1
else
  printf '0\n'
fi
"#,
    );
    let preview = success(run(home, &["clean", "--pacman-old", "--dry-run"]));
    assert!(preview.contains("example-1-1-any.pkg.tar.zst"));
    assert!(!preview.contains("example-2-1-any.pkg.tar.zst"));
    assert!(!preview.contains("example-3-1-any.pkg.tar.zst"));
    success(run(home, &["clean", "--pacman-old", "--yes"]));
    assert!(!cache.join("example-1-1-any.pkg.tar.zst").exists());
    assert!(cache.join("example-2-1-any.pkg.tar.zst").exists());
    assert!(cache.join("example-3-1-any.pkg.tar.zst").exists());
}

#[test]
fn clean_shell_preserves_history_held_open_by_a_concurrent_writer() {
    use std::io::Write;
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let path = home.join(".zsh_history");
    let mut writer = fs::OpenOptions::new()
        .create_new(true)
        .append(true)
        .open(&path)
        .unwrap();
    let original = b": 1:0;cmd\n: 2:0;cmd\n";
    writer.write_all(original).unwrap();
    let cleanup = run(
        home,
        &[
            "clean",
            "--shell",
            "--shell-mode",
            "duplicates",
            "--yes",
            "--confirm-shell",
        ],
    );
    assert!(!cleanup.status.success());
    assert!(String::from_utf8_lossy(&cleanup.stdout).contains("Another process may write"));
    writer.write_all(b": 3:0;kept\n").unwrap();
    drop(writer);
    success(run(
        home,
        &[
            "clean",
            "--shell",
            "--shell-mode",
            "duplicates",
            "--yes",
            "--confirm-shell",
        ],
    ));
    assert_eq!(fs::read(path).unwrap(), b": 2:0;cmd\n: 3:0;kept\n");
}

#[test]
fn clean_thumbnails_removes_verified_pngs_only() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let thumbs = home.join(".cache/thumbnails/normal");
    fs::create_dir_all(&thumbs).unwrap();
    let valid = thumbs.join(format!("{}.png", "a".repeat(32)));
    let invalid = thumbs.join(format!("{}.png", "b".repeat(32)));
    let unrelated = thumbs.join("family.png");
    fs::write(&valid, b"\x89PNG\r\n\x1a\n").unwrap();
    fs::write(&invalid, b"other content").unwrap();
    fs::write(&unrelated, b"\x89PNG\r\n\x1a\n").unwrap();
    let preview = success(run(home, &["clean", "--thumbnails", "--dry-run"]));
    assert!(preview.contains(valid.to_str().unwrap()));
    assert!(valid.exists());
    success(run(home, &["clean", "--thumbnails", "--yes"]));
    assert!(!valid.exists());
    assert!(invalid.exists());
    assert!(unrelated.exists());
}

#[test]
fn clean_manager_reports_permission_failures_and_continues_with_other_targets() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let denied = home.join("Projects/denied/node_modules");
    let ready = home.join("Projects/ready/node_modules");
    for path in [&denied, &ready] {
        fs::create_dir_all(path).unwrap();
        fs::write(path.parent().unwrap().join("package.json"), "{}").unwrap();
        fs::write(path.join("cache"), "data").unwrap();
    }
    fs::set_permissions(&denied, fs::Permissions::from_mode(0)).unwrap();
    let output = run(
        home,
        &["clean", "--node-modules", "--yes", "--confirm-projects"],
    );
    fs::set_permissions(&denied, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(!output.status.success());
    let report = String::from_utf8_lossy(&output.stdout);
    assert!(report.contains("Permission denied"), "{report}");
    assert!(report.contains("ready/node_modules  removed"), "{report}");
    assert!(denied.join("cache").exists());
    assert!(!ready.exists());
}

#[test]
fn noninteractive_clean_displays_help_without_starting_a_popup() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let help = success(run(home, &["clean", "--help"]));
    assert_eq!(success(run(home, &["clean"])), help);
    assert!(!run(home, &["__cleanup-ui"]).status.success());
}

#[test]
fn clean_menu_previews_mixed_scopes_and_cancels_without_deleting() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let run_menu = || {
        // Give the CLI a controlling terminal but keep the picker deterministic.
        let cli = command(home, &[]);
        let mut terminal = Command::new("/usr/bin/script");
        for (key, value) in cli.get_envs() {
            if let Some(value) = value {
                terminal.env(key, value);
            } else {
                terminal.env_remove(key);
            }
        }
        terminal
            .env("SHELL", "/bin/sh")
            .env("ARCH_BIN", cli.get_program())
            .args(["-qec", r#"exec "$ARCH_BIN" clean"#, "/dev/null"])
            .output()
            .unwrap()
    };
    script(home, "cargo", r#": > "$HOME/cleaned""#);
    script(home, "fzf", "exit 130");
    assert!(!success(run_menu()).contains("Would run"));
    script(
        home,
        "fzf",
        r#"
        /usr/bin/cat > "$HOME/rows"
        for scope in section:Build --build --package-caches; do
            echo "80 24 toggle $scope" > "$ARCH_MENU/events"
            IFS= read -r response < "$ARCH_MENU/replies"
        done
        printf '%s' "$response" > "$HOME/actions"
        /usr/bin/cat "$ARCH_MENU/rows" >> "$HOME/actions"
        echo --build
        "#,
    );
    let preview = success(run_menu());
    let rows = fs::read_to_string(home.join("rows")).unwrap();
    let records: Vec<_> = rows.split_terminator('\0').collect();
    assert!(records.iter().all(|record| !record.contains('\n')));
    assert_eq!(
        records.iter().filter(|row| row.starts_with("--")).count(),
        25
    );
    let headings: Vec<_> = records
        .iter()
        .filter_map(|record| {
            let (key, text) = record.split_once('\t')?;
            let heading = key.strip_prefix("section:")?;
            assert_eq!(text, format!("  \x1b[2m{heading}\x1b[22m"));
            Some(heading)
        })
        .collect();
    assert_eq!(headings, ["Packages", "Build", "System & History"]);
    assert!(
        rows.contains("  \x1b[38;2;119;119;119m\u{f0131}\x1b[39m Shell history · duplicates only")
    );
    let selected = fs::read_to_string(home.join("actions")).unwrap();
    assert_eq!(
        selected
            .matches("  \x1b[38;2;189;189;189m\u{f0132}\x1b[39m ")
            .count(),
        2
    );
    assert!(selected.contains("Preview ↵"));
    assert!(!selected.contains("Search"));
    assert!(selected.contains("2 selected"));
    assert!(preview.contains("Would run cargo clean"), "{preview}");
    assert!(preview.contains("Bun cache"), "{preview}");
    assert!(!home.join("cleaned").exists());
    script(home, "fzf", "echo --yes");
    assert!(!run_menu().status.success());
}

#[test]
fn desktop_cleanup_requires_confirmation_and_limits_selected_targets() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let state = home.join(".local/state/rofi-emoji");
    let previews = home.join(".cache/wallpaper-picker");
    let ssh = home.join(".local/share/arch-ssh");
    for dir in [&state, &previews, &ssh, &home.join("Pictures")] {
        fs::create_dir_all(dir).unwrap();
    }
    let usage = state.join("usage");
    let thumbnail = previews.join(format!("{}.png", "a".repeat(64)));
    let unrelated = previews.join("family.png");
    let vault = ssh.join("vault.enc");
    let picture = home.join("Pictures/current.png");
    fs::write(&usage, "😀\t12\n🦀\t1\n").unwrap();
    fs::write(state.join("favorites"), "🐱").unwrap();
    for file in [&thumbnail, &unrelated, &picture] {
        fs::write(file, b"\x89PNG\r\n\x1a\nfixture preview").unwrap();
    }
    fs::write(&vault, b"vault fixture").unwrap();
    script(
        home,
        "notify-send",
        "printf 'done\\n' >> \"$HOME/completions\"",
    );

    let dry = success(run(home, &["clean", "--emoji", "--cache", "--dry-run"]));
    assert!(dry.contains("2 entries"));
    assert!(!dry.contains("SSH history"));
    assert!(!run(home, &["clean", "--emoji", "--cache"]).status.success());
    assert!(thumbnail.exists());
    assert!(!home.join("completions").exists());
    assert_eq!(fs::read_to_string(&usage).unwrap(), "😀\t12\n🦀\t1\n");
    assert_eq!(
        fs::metadata(&usage).unwrap().permissions().mode() & 0o777,
        0o644
    );

    for flag in ["--launcher", "--search", "--wallpaper", "--ssh"] {
        let preview = success(run(home, &["clean", flag, "--dry-run"]));
        assert!(preview.contains("unavailable"), "{preview}");
    }
    assert!(!run(home, &["clean", "--backups"]).status.success());
    let result = success(run(home, &["clean", "--emoji", "--cache", "--yes"]));
    assert!(result.contains("Emoji history  removed  2 entries"));
    assert!(result.contains("Application cache  removed  1 entries"));
    assert_eq!(fs::read(&usage).unwrap(), b"");
    assert_eq!(fs::read_to_string(state.join("favorites")).unwrap(), "🐱");
    assert_eq!(fs::read(&vault).unwrap(), b"vault fixture");
    assert!(unrelated.exists() && picture.exists());
    assert!(!thumbnail.exists());
    assert!(!home.join("completions").exists());
    assert!(success(run(home, &["clean", "--emoji", "--cache", "--yes"])).contains("empty"));
}

#[test]
fn desktop_cleanup_resolves_shell_history_and_refuses_links() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let state = home.join(".local/state");
    let fish = home.join(".config/fish");
    let fish_data = home.join(".local/share/fish");
    for dir in [&state, &fish, &fish_data] {
        fs::create_dir_all(dir).unwrap();
    }
    let bash = state.join("bash-custom-history");
    let zsh = home.join(".zsh_history");
    let fish_history = fish_data.join("work_history");
    fs::write(
        home.join(".bashrc"),
        "HISTFILE=\"$HOME/.local/state/bash-custom-history\"\n",
    )
    .unwrap();
    fs::write(home.join(".zshrc"), "HISTFILE=~/.zsh_history\n").unwrap();
    fs::write(fish.join("config.fish"), "set -g fish_history work\n").unwrap();
    for path in [&bash, &zsh, &fish_history] {
        fs::write(path, "fixture command\n").unwrap();
    }
    assert!(!run(home, &["clean", "--shell", "--yes"]).status.success());
    assert!(
        success(run(home, &["clean", "--shell", "--dry-run"])).contains("in-memory history back")
    );
    for (name, target) in [("bash", &bash), ("fish", &fish_history), ("zsh", &zsh)] {
        success(run(
            home,
            &[
                "clean",
                "--shell",
                "--shell-type",
                name,
                "--yes",
                "--confirm-shell",
            ],
        ));
        assert_eq!(fs::read(target).unwrap(), b"");
    }

    let outside = home.join("credentials.fixture");
    fs::write(&outside, "protected").unwrap();
    fs::remove_file(&zsh).unwrap();
    symlink(&outside, &zsh).unwrap();
    assert!(
        !run(home, &["clean", "--shell", "--yes", "--confirm-shell"])
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(outside).unwrap(), "protected");
    let outside_emoji = home.join("emoji-folder");
    fs::create_dir(&outside_emoji).unwrap();
    fs::write(outside_emoji.join("usage"), "😀\t4\n").unwrap();
    symlink(&outside_emoji, state.join("rofi-emoji")).unwrap();
    assert!(!run(home, &["clean", "--emoji", "--yes"]).status.success());
    assert_eq!(
        fs::read_to_string(outside_emoji.join("usage")).unwrap(),
        "😀\t4\n"
    );
}

#[test]
fn shell_duplicate_cleanup_keeps_the_newest_record_and_requires_confirmation() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let path = home.join(".zsh_history");
    let original = ": 11:0;printf fixture\\\n continuation\n: 12:0;unique fixture\n: 13:2;printf fixture\\\n continuation\n";
    fs::write(&path, original).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let preview = success(run(
        home,
        &[
            "clean",
            "--shell",
            "--shell-mode",
            "duplicates",
            "--dry-run",
        ],
    ));
    assert!(preview.contains("1 entries"));
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    assert!(
        !run(
            home,
            &["clean", "--shell", "--shell-mode", "duplicates", "--yes"]
        )
        .status
        .success()
    );
    success(run(
        home,
        &[
            "clean",
            "--shell",
            "--shell-mode",
            "duplicates",
            "--yes",
            "--confirm-shell",
        ],
    ));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        ": 12:0;unique fixture\n: 13:2;printf fixture\\\n continuation\n"
    );
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(
        success(run(
            home,
            &[
                "clean",
                "--shell",
                "--shell-mode",
                "duplicates",
                "--dry-run"
            ]
        ))
        .contains("empty")
    );
}

#[test]
fn clipboard_cleanup_uses_the_native_transaction_without_changing_the_db_inode() {
    use std::io::Write;
    use std::os::unix::fs::MetadataExt;
    let cliphist = Path::new("/usr/bin/cliphist");
    if !cliphist.is_file() {
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let db = home.join(".cache/cliphist/custom-db");
    fs::create_dir_all(home.join(".config/cliphist")).unwrap();
    fs::write(
        home.join(".config/cliphist/config"),
        format!("db-path {}\n", db.display()),
    )
    .unwrap();
    let image = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\0\0\0\0\x3a\x7e\x9b\x55\0\0\0\x0aIDAT\x78\x9c\x63\xa8\x07\0\0\x81\0\x80\xd3\x94\x53\x4a\0\0\0\0IEND\xae\x42\x60\x82";
    let store = |content: &[u8]| {
        let mut store = Command::new(cliphist)
            .args(["-config-path", "/dev/null", "-db-path"])
            .arg(&db)
            .arg("store")
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        store.stdin.take().unwrap().write_all(content).unwrap();
        assert!(store.wait().unwrap().success());
    };
    for content in [
        b"fixture clipboard one".as_slice(),
        b"fixture clipboard two",
        image,
    ] {
        store(content);
    }
    fs::create_dir(home.join("tools")).unwrap();
    symlink(cliphist, home.join("tools/cliphist")).unwrap();
    script(
        home,
        "wl-copy",
        "printf '%s\\n' \"$@\" >> \"$HOME/selections\"",
    );
    let before = fs::read(&db).unwrap();
    let inode = fs::metadata(&db).unwrap().ino();
    let preview = success(run(home, &["clean", "--clipboard", "--dry-run"]));
    assert!(preview.contains("3 entries"), "{preview}");
    assert!(!preview.contains("fixture clipboard"));
    assert_eq!(fs::read(&db).unwrap(), before);
    let cleaned = success(run(home, &["clean", "--clipboard", "--yes"]));
    assert!(cleaned.contains("removed  3 entries"));
    assert_eq!(fs::metadata(&db).unwrap().ino(), inode);
    assert!(!home.join("selections").exists());
    assert!(success(run(home, &["clean", "--clipboard", "--dry-run"])).contains("empty"));

    store(b"entry selected in the preview");
    fs::remove_file(home.join("tools/cliphist")).unwrap();
    script(
        home,
        "cliphist",
        r#"
        for argument do operation="$argument"; done
        if [ "$operation" = delete ]; then
            printf 'clipboard event after snapshot' |
                /usr/bin/cliphist -config-path /dev/null -db-path "$HOME/.cache/cliphist/custom-db" store
        fi
        exec /usr/bin/cliphist "$@"
    "#,
    );
    assert!(success(run(home, &["clean", "--clipboard", "--yes"])).contains("removed  1 entr"));
    assert!(success(run(home, &["clean", "--clipboard", "--dry-run"])).contains("1 entr"));
    fs::remove_file(home.join("tools/cliphist")).unwrap();
    symlink(cliphist, home.join("tools/cliphist")).unwrap();
    success(run(
        home,
        &[
            "clean",
            "--clipboard",
            "--clear-clipboard",
            "--include-pinned",
            "--yes",
        ],
    ));
    assert_eq!(
        fs::read_to_string(home.join("selections")).unwrap(),
        "--clear\n--primary\n--clear\n"
    );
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
    let launcher = home.join(".local/share/applications/io.github.arch.CleanupManager.desktop");
    fs::create_dir_all(launcher.parent().unwrap()).unwrap();
    fs::write(&launcher, "previous launcher").unwrap();
    assert!(success(run(home, &["install-binary"])).contains("Would remove retired launcher"));
    assert!(launcher.is_file());
    fs::write(home.join("unrelated"), "keep").unwrap();
    success(run(home, &["install-binary", "--apply"]));
    assert!(!launcher.exists());
    let backups: Vec<_> = fs::read_dir(home.join(".local/state/arch/backups"))
        .unwrap()
        .collect();
    assert_eq!(backups.len(), 1);
    let backup = backups[0].as_ref().unwrap().path();
    assert_eq!(fs::read_to_string(backup.join("arch")).unwrap(), "previous");
    assert_eq!(
        fs::read_to_string(backup.join(launcher.file_name().unwrap())).unwrap(),
        "previous launcher"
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
fn volume_handles_pamixer_false_status_and_grid_aliases() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    script(
        home,
        "pamixer",
        "case \"$*\" in\n  *--get-mute*) echo false; exit 1;;\n  *--get-volume*) echo 42;;\n  *) printf '%s\\n' \"$*\" > \"$HOME/request\";;\nesac",
    );
    script(
        home,
        "notify-send",
        r#"printf '%s\n' "$@" > "$HOME/volume-notification""#,
    );
    assert_eq!(success(run(home, &["volume", "get"])).trim(), "42 %");
    success(run(home, &["volume", "inc-precise"]));
    assert_eq!(
        fs::read_to_string(home.join("request")).unwrap().trim(),
        "--allow-boost --set-limit 150 --set-volume 45"
    );
    let notification = fs::read_to_string(home.join("volume-notification")).unwrap();
    assert!(notification.lines().any(|arg| arg == "int:value:42"));
    assert!(notification.contains("x-canonical-private-synchronous:volume_notif"));
    assert!(!notification.contains("42%"));
    success(run(home, &["volume", "toggle-mic"]));
    assert_eq!(
        fs::read_to_string(home.join("request")).unwrap().trim(),
        "--default-source -m"
    );
    let notification = fs::read_to_string(home.join("volume-notification")).unwrap();
    assert!(notification.contains("x-canonical-private-synchronous:microphone_notif"));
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
    assert_eq!(entries.len(), 87);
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

fn radio(home: &Path, id: &str, kind: &str, soft: &str, hard: &str) {
    let dir = home.join("radios").join(id);
    fs::create_dir_all(&dir).unwrap();
    for (field, value) in [("type", kind), ("soft", soft), ("hard", hard)] {
        fs::write(dir.join(field), value).unwrap();
    }
}

#[test]
fn airplane_controls_only_wlan_and_verifies_the_kernel_result() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    fs::write(home.join("device"), []).unwrap();
    radio(home, "rfkill0", "bluetooth", "1", "0");
    assert!(!run(home, &["airplanemode", "--on"]).status.success());
    assert!(fs::read(home.join("device")).unwrap().is_empty());
    radio(home, "rfkill1", "wlan", "0", "0");
    assert_eq!(
        success(run(home, &["airplanemode", "--status"])).trim(),
        "off"
    );
    assert_eq!(success(run(home, &["airplanemode", "--off"])).trim(), "off");
    assert_eq!(
        fs::read(home.join("device")).unwrap(),
        [0, 0, 0, 0, 1, 3, 0, 0]
    );
    // A regular file records the kernel request but cannot apply it.
    assert!(!run(home, &["airplanemode", "--toggle"]).status.success());
    assert_eq!(
        fs::read(home.join("device")).unwrap(),
        [0, 0, 0, 0, 1, 3, 1, 0]
    );
    radio(home, "rfkill1", "wlan", "1", "0");
    assert_eq!(success(run(home, &["airplanemode", "--on"])).trim(), "on");
    radio(home, "rfkill1", "wlan", "0", "1");
    let result = run(home, &["airplanemode", "--off"]);
    assert!(String::from_utf8_lossy(&result.stderr).contains("hardware-blocked"));
    assert!(!run(home, &["airplanemode", "--invalid"]).status.success());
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
        "mirrors",
        "updatemirrors",
        "rainbowborders-backup",
    ] {
        assert!(success(run(home, &[name, "--help"])).contains("Usage: arch"));
    }
    assert!(success(run(home, &["--help"])).contains("mirrors"));
    let mirrors_help = success(run(home, &["mirrors", "--help"]));
    assert!(mirrors_help.contains("├── --update"));
    assert!(mirrors_help.contains("└── --install"));
    script(home, "id", "printf '1000\\n'");
    for args in [
        &["mirrors", "--update"][..],
        &["mirrors", "--install"][..],
        &["updatemirrors"][..],
    ] {
        let out = run(home, args);
        assert!(!out.status.success());
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("Run arch mirrors with sudo"),
            "{:?}",
            args
        );
    }
    let bad = run(home, &["mirrors", "--bogus"]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("Unknown mirrors option"));
    let conflict = run(home, &["mirrors", "--update", "--install"]);
    assert!(!conflict.status.success());
    assert!(String::from_utf8_lossy(&conflict.stderr).contains("Choose one mirrors action"));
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
            .env("ARCH_RFKILL_SYSFS", home.join("radios"))
            .env("ARCH_RFKILL_DEVICE", home.join("device"))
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

#[test]
fn display_scale_passes_the_factor_to_the_focused_monitor() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    script(
        home,
        "hyprctl",
        r#"
case "$1" in
    -j)
        scale=1
        if [ -f "$HOME/applied" ]; then scale=1.2; fi
        printf '[{"name":"DP-1","scale":1},{"name":"eDP-1","focused":true,"scale":%s,"width":1920,"height":1200,"x":0,"y":0,"transform":0,"refreshRate":60}]' "$scale"
        ;;
    eval)
        [ "$2" = 'hl.monitor({ output = "eDP-1", scale = 1.2 })' ] || exit 1
        : > "$HOME/applied"
        ;;
    *) exit 1 ;;
esac"#,
    );
    for invalid in ["0", "-1", "NaN", "inf", "abc"] {
        assert!(!run(home, &["display", "--scale", invalid]).status.success());
    }
    assert_eq!(
        success(run(home, &["display", "--scale", "1.2"])).trim(),
        "eDP-1: 1.2×"
    );
    let path = home.join(".config/hypr/user_configs/monitors.lua");
    let rule = "hl.monitor({ output = \"eDP-1\", scale = 1.2 })\n";
    assert_eq!(fs::read_to_string(&path).unwrap(), rule);
    // Existing sessions can already be at the requested scale before it is saved.
    fs::write(&path, rule.replace("1.2", "1")).unwrap();
    assert_eq!(
        success(run(home, &["display", "--get"])).trim(),
        "eDP-1: 1.2×"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), rule.replace("1.2", "1"));
    success(run(home, &["display", "--scale", "1.2"]));
    assert_eq!(fs::read_to_string(&path).unwrap(), rule);
    assert!(!run(home, &["display", "--scale", "1.25"]).status.success());
    assert_eq!(fs::read_to_string(&path).unwrap(), rule);
    let linked = home.join("linked.lua");
    symlink(&path, &linked).unwrap();
    let rejected = command(home, &["display", "--scale", "1.5"])
        .env("DP_MONITORS_LUA", &linked)
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(linked.is_symlink());
    assert_eq!(fs::read_to_string(&path).unwrap(), rule);
}

#[test]
fn notify_cli_help_and_validation_need_no_dbus() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    assert!(success(run(home, &["notifyd", "--help"])).contains("Usage: arch notifyd"));
    let client_help = success(run(home, &["notify-client", "--help"]));
    assert!(client_help.contains("-swb"));
    assert!(client_help.contains("--toggle-panel"));
    assert!(!run(home, &["notifyd", "--extra"]).status.success());
    assert!(!run(home, &["notify-client"]).status.success());
    assert!(!run(home, &["notify-client", "--bogus"]).status.success());
    assert!(fs::read_dir(home).unwrap().next().is_none());
}

#[test]
fn ssh_manager_cli_keyhints_and_help_do_not_launch_ui() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let help = success(run(home, &["rofi-ssh-menu", "--help"]));
    assert!(help.contains("Usage: arch rofi-ssh-menu [--keys]"));
    assert!(help.contains("Shift+F10 / Menu"));
    assert!(help.contains("F3 / Ctrl+N"));
    let keys = success(run(home, &["rofi-ssh-menu", "--keys"]));
    assert!(keys.contains("F9 / Ctrl+,"));
    assert!(keys.contains("Ctrl+Enter"));
    assert!(!run(home, &["rofi-ssh-menu", "--unknown"]).status.success());
    assert!(fs::read_dir(home).unwrap().next().is_none());
}

#[test]
fn ssh_shortcut_and_launcher_target_the_native_manager() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |path: &str| fs::read_to_string(root.join(path)).unwrap();
    assert!(
        read(".config/hypr/configs/system_keybinds.lua")
            .contains(r#"bind("SUPER", "C", exec_cmd("$HOME/.local/bin/arch ssh manager")"#)
    );
    let desktop = read("assets/desktop/io.github.arch.SshManager.desktop");
    assert!(desktop.contains(r#"Exec="@@DOTFILES_HOME@@/.local/bin/arch" ssh manager"#));
    assert!(desktop.contains("Icon=io.github.arch.SshManager"));
    assert!(!read(".config/hypr/lua/startup.lua").contains("ssh_manager"));
    assert!(
        !root
            .join(".config/quickshell/ssh_manager/shell.qml")
            .exists()
    );
}

#[test]
fn ssh_ui_backend_manages_hosts_settings_and_master_rekey_securely() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;

    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    fs::create_dir_all(home.join(".ssh")).unwrap();
    fs::write(
        home.join(".ssh/config"),
        "Host swan-vps\n  HostName 203.0.113.10\n  User root\n",
    )
    .unwrap();

    script(
        home,
        "notify-send",
        "printf '%s\\n' \"$*\" >> \"$HOME/notifications\"",
    );

    let mut child = Command::new(env!("CARGO_BIN_EXE_arch"))
        .arg("__ssh-ui")
        .env("HOME", home)
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}/no-test-bus", home.display()),
        )
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("XDG_RUNTIME_DIR", home)
        .env("PATH", home.join("tools"))
        .env_remove("ARCH_REPO")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let mut stdin = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut read_event = || -> serde_json::Value {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    };

    let init = read_event();
    assert_eq!(init["event"], "state");
    assert_eq!(init["unlocked"], false);
    assert!(init.get("settings").is_none());
    assert!(init["hosts"].as_array().unwrap().is_empty());

    writeln!(
        stdin,
        "{}",
        serde_json::json!({
            "op": "save_host",
            "source": null,
            "duplicate": false,
            "name": "app-prod",
            "hostname": "203.0.113.20",
            "port": "22",
            "user": "deploy",
            "auth": "password",
            "password": "ssh-password-fixture",
            "replaceCredential": true
        })
    )
    .unwrap();
    let locked = read_event();
    assert_eq!(locked["event"], "error");
    assert_eq!(locked["message"], "Unlock the vault first");

    writeln!(
        stdin,
        "{}",
        serde_json::json!({
            "op": "unlock", "master": "master-one", "confirm": "master-one"
        })
    )
    .unwrap();
    let initialized = read_event();
    assert_eq!(initialized["settings"]["defaultPort"], 22);

    writeln!(
        stdin,
        "{}",
        serde_json::json!({
            "op": "save_host",
            "source": null,
            "duplicate": false,
            "name": "app-prod",
            "hostname": "203.0.113.20",
            "port": "22",
            "user": "deploy",
            "auth": "password",
            "password": "ssh-password-fixture",
            "replaceCredential": true
        })
    )
    .unwrap();
    let saved = read_event();
    assert_eq!(saved["event"], "state");
    assert_eq!(saved["unlocked"], true);
    assert_eq!(saved["hosts"].as_array().unwrap().len(), 2);

    let vault_file = home.join(".local/share/arch-ssh/hosts-v1.json");
    assert_eq!(
        fs::metadata(&vault_file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        fs::metadata(vault_file.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    let raw = fs::read_to_string(&vault_file).unwrap();
    assert!(!raw.contains("master-one"));
    assert!(!raw.contains("ssh-password-fixture"));

    script(home, "alacritty", "exit 0");
    fs::write(home.join("tools/ghostty"), "not executable").unwrap();
    let options_request = serde_json::json!({"op": "terminal_options"});
    writeln!(stdin, "{options_request}").unwrap();
    let options = read_event();
    assert_eq!(options["terminal"], "auto");
    assert_eq!(
        options["options"],
        serde_json::json!([["alacritty", "Alacritty"]])
    );

    writeln!(
        stdin,
        "{}",
        serde_json::json!({
            "op": "save_settings",
            "defaultPort": "2222",
            "defaultUsername": "ops",
            "autoLockSeconds": 60,
            "terminal": "alacritty",
            "lockOnConnect": false
        })
    )
    .unwrap();
    let updated_settings = read_event();
    assert_eq!(updated_settings["event"], "state");
    assert_eq!(updated_settings["settings"]["defaultPort"], 2222);
    assert_eq!(updated_settings["settings"]["defaultUsername"], "ops");
    assert_eq!(updated_settings["settings"]["autoLockSeconds"], 60);
    assert_eq!(updated_settings["settings"]["terminal"], "alacritty");
    assert_eq!(updated_settings["settings"]["lockOnConnect"], false);

    writeln!(stdin, "{options_request}").unwrap();
    assert_eq!(read_event()["terminal"], "alacritty");
    fs::remove_file(home.join("tools/alacritty")).unwrap();
    writeln!(stdin, "{options_request}").unwrap();
    let options = read_event();
    assert_eq!(options["options"], serde_json::json!([]));
    assert_eq!(options["terminal"], "auto");
    let connect = serde_json::json!({"op": "connect", "name": "swan-vps"});
    writeln!(stdin, "{connect}").unwrap();
    let error = read_event();
    assert_eq!(error["event"], "error");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("No supported terminal emulator")
    );

    writeln!(
        stdin,
        "{}",
        serde_json::json!({
            "op": "change_master",
            "current": "master-one",
            "next": "master-two",
            "confirm": "master-two"
        })
    )
    .unwrap();
    let rekeyed = read_event();
    assert_eq!(rekeyed["event"], "state");
    assert_eq!(rekeyed["rekeyed"], true);

    let notifications = fs::read_to_string(home.join("notifications")).unwrap();
    assert!(notifications.contains("Settings saved"));
    assert!(notifications.contains("Master password updated"));

    writeln!(stdin, "{}", serde_json::json!({"op": "lock"})).unwrap();
    let locked = read_event();
    assert_eq!(locked["unlocked"], false);
    assert!(locked["hosts"].as_array().unwrap().is_empty());

    writeln!(
        stdin,
        "{}",
        serde_json::json!({"op": "unlock", "master": "master-one"})
    )
    .unwrap();
    assert_eq!(read_event()["event"], "error");

    writeln!(
        stdin,
        "{}",
        serde_json::json!({"op": "unlock", "master": "master-two"})
    )
    .unwrap();
    let unlocked = read_event();
    assert_eq!(unlocked["unlocked"], true);
    assert_eq!(unlocked["hosts"].as_array().unwrap().len(), 2);

    script(
        home,
        "wezterm",
        r#"printf '%s\n' "$@" > "$HOME/terminal-args""#,
    );
    writeln!(stdin, "{connect}").unwrap();
    assert_eq!(read_event()["event"], "connected");
    assert!(child.wait().unwrap().success());
    assert_eq!(
        fs::read_to_string(home.join("terminal-args"))
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        [
            "start",
            "--",
            "ssh",
            "-oStrictHostKeyChecking=yes",
            "-F",
            home.join("arch-ssh-keepalive.conf").to_str().unwrap(),
            "--",
            "swan-vps"
        ]
    );
}

#[test]
fn ssh_init_initializes_vault_once_and_skips_when_already_configured() {
    use std::io::Write;
    use std::process::Stdio;

    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let data = home.join("data");

    let run_init = |input: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_arch"))
            .arg("__ssh-init")
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_DATA_HOME", &data)
            .env("XDG_RUNTIME_DIR", home)
            .env_remove("ARCH_REPO")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };

    // Empty input skips setup without creating a vault.
    let skipped = run_init("\n");
    assert!(skipped.status.success());
    assert!(String::from_utf8_lossy(&skipped.stdout).contains("Skipped SSH vault setup"));
    assert!(!data.join("arch-ssh/hosts-v1.json").exists());

    // Mismatched confirmation retries, then matching confirmation initializes the vault.
    let initialized =
        run_init("first-pass\nwrong-confirm\nvault-master-secret\nvault-master-secret\n");
    assert!(
        initialized.status.success(),
        "{}",
        String::from_utf8_lossy(&initialized.stderr)
    );
    assert!(String::from_utf8_lossy(&initialized.stderr).contains("Master passwords differ"));
    assert!(String::from_utf8_lossy(&initialized.stdout).contains("Initialized SSH vault"));

    let dir_mode = fs::metadata(data.join("arch-ssh"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    let vault_path = data.join("arch-ssh/hosts-v1.json");
    let file_mode = fs::metadata(&vault_path).unwrap().permissions().mode() & 0o777;
    assert_eq!(dir_mode, 0o700);
    assert_eq!(file_mode, 0o600);

    let vault_contents = fs::read_to_string(&vault_path).unwrap();
    assert!(!vault_contents.contains("vault-master-secret"));
    assert!(vault_contents.contains("\"header\""));

    // Subsequent runs detect the existing vault and exit without rewriting or prompting.
    let before = fs::read(&vault_path).unwrap();
    let again = run_init("");
    assert!(again.status.success());
    assert!(String::from_utf8_lossy(&again.stdout).contains("SSH vault already initialized"));
    assert_eq!(fs::read(&vault_path).unwrap(), before);
}

#[test]
fn configuration_install_deploys_arch_quick_settings_and_supports_repeat_updates() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let target = home.join("desktop with spaces");
    // Syntax validation itself is covered by arch check; keep this deployment
    // test independent of which desktop tools the test runner has installed.
    for validator in ["luac", "zsh", "bash"] {
        script(home, validator, "exit 0");
    }
    let args = [
        "install",
        "--config",
        "--apply",
        "--target-home",
        target.to_str().unwrap(),
    ];
    let preview = success(run(
        home,
        &[
            "install",
            "--config",
            "--dry-run",
            "--target-home",
            target.to_str().unwrap(),
        ],
    ));
    assert!(preview.contains("Preview:"));
    assert!(!target.exists());
    success(run(home, &args));
    for name in [
        ".local/bin/arch",
        ".config/systemd/user/arch-notify.service",
        ".config/arch/notifications/config.json",
        ".config/arch/notifications/style.css",
        ".config/waybar/config",
        ".config/waybar/modulescustom",
        ".config/waybar/modulesgroups",
        ".config/waybar/calendar/shell.qml",
        ".config/quickshell/app_launcher/shell.qml",
        ".local/share/applications/io.github.arch.SshManager.desktop",
        ".local/share/icons/hicolor/scalable/apps/io.github.arch.SshManager.svg",
        ".config/fcitx5/config",
        ".config/fcitx5/profile",
        ".zshrc",
    ] {
        assert!(
            target.join(name).is_file(),
            "Missing installed file: {name}"
        );
    }
    let json = |name: &str| -> serde_json::Value {
        serde_json::from_slice(&fs::read(target.join(name)).unwrap()).unwrap()
    };
    assert_eq!(
        json(".config/arch/notifications/config.json")["control-center-height"],
        450
    );
    assert_eq!(
        json(".config/waybar/modulesgroups")["group/controls"]["modules"],
        serde_json::json!([
            "custom/network_popup",
            "custom/bluetooth_popup",
            "custom/quick_settings",
            "custom/notifications"
        ])
    );
    assert_eq!(
        json(".config/waybar/modulescustom")["custom/quick_settings"]["on-click"],
        "busctl --user --auto-start=no call org.arch.Notify /org/arch/Notify org.arch.Notify TogglePopup s quick 2>/dev/null || exec $HOME/.local/bin/arch notify-client --quick-settings"
    );
    assert!(
        fs::read_to_string(target.join(".config/systemd/user/arch-notify.service"))
            .unwrap()
            .contains("ExecStart=%h/.local/bin/arch notifyd")
    );
    let activation =
        target.join(".local/share/dbus-1/services/org.freedesktop.Notifications.service");
    let shipped_activation = fs::read_to_string(&activation).unwrap();
    assert!(
        shipped_activation
            .lines()
            .any(|line| line == "Name=org.freedesktop.Notifications")
    );
    assert!(
        shipped_activation
            .lines()
            .any(|line| line == "SystemdService=arch-notify.service")
    );
    fs::write(&activation, "custom provider").unwrap();
    let binary = target.join(".local/bin/arch");
    assert!(
        success(
            Command::new(&binary)
                .args(["notify-client", "--help"])
                .output()
                .unwrap()
        )
        .contains("--quick-settings")
    );
    assert!(
        fs::read_to_string(target.join(".zshrc"))
            .unwrap()
            .contains("$HOME/.local/bin")
    );
    assert!(
        !fs::read_to_string(target.join(".config/waybar/style.css"))
            .unwrap()
            .contains("@@DOTFILES_HOME@@")
    );
    fs::write(target.join("keep-user-file"), "user content").unwrap();
    let config = target.join(".config/arch/notifications/config.json");
    fs::write(&config, r#"{"control-center-height":426}"#).unwrap();
    let starship = target.join(".config/starship.toml");
    let shipped_starship = fs::read(&starship).unwrap();
    let local_starship = b"add_newline = false\n";
    fs::write(&starship, local_starship).unwrap();
    use std::os::unix::fs::MetadataExt;
    let unchanged = target.join(".config/waybar/modulesgroups");
    let inode = fs::metadata(&unchanged).unwrap().ino();
    let style = target.join(".config/waybar/style.css");
    fs::remove_file(&style).unwrap();
    std::os::unix::fs::symlink(target.join("keep-user-file"), &style).unwrap();
    let mut preview = args;
    preview[2] = "--dry-run";
    assert!(
        success(run(home, &preview)).contains("Keep local: .config/arch/notifications/config.json")
    );
    assert!(success(run(home, &args)).contains("Keep local: .config/waybar/style.css"));
    assert_eq!(
        json(".config/arch/notifications/config.json")["control-center-height"],
        426
    );
    assert_eq!(fs::read_to_string(&activation).unwrap(), "custom provider");
    assert!(style.is_symlink());
    assert_eq!(fs::metadata(&unchanged).unwrap().ino(), inode);
    assert_eq!(fs::read(&starship).unwrap(), local_starship);
    let mut overwrite_preview = preview.to_vec();
    overwrite_preview.push("--overwrite");
    assert!(success(run(home, &overwrite_preview)).contains("Update: .config/starship.toml"));
    assert_eq!(fs::read(&starship).unwrap(), local_starship);
    let mut overwrite = args.to_vec();
    overwrite.push("--overwrite");
    success(run(home, &overwrite));
    assert_eq!(fs::read_to_string(&activation).unwrap(), shipped_activation);
    assert_eq!(fs::read(&starship).unwrap(), shipped_starship);
    assert!(!style.is_symlink());
    assert_eq!(
        json(".config/arch/notifications/config.json")["control-center-height"],
        450
    );
    assert_eq!(
        fs::read_to_string(target.join("keep-user-file")).unwrap(),
        "user content"
    );
    assert!(
        fs::read_dir(target.join(".local/state/arch/backups"))
            .unwrap()
            .flatten()
            .any(|entry| {
                fs::read_to_string(entry.path().join(".config/arch/notifications/config.json"))
                    .ok()
                    .as_deref()
                    == Some(r#"{"control-center-height":426}"#)
            })
    );
}

#[test]
fn desktop_install_can_skip_reflector() {
    let home = tempfile::tempdir().unwrap();
    for validator in ["luac", "zsh", "bash"] {
        script(home.path(), validator, "exit 0");
    }
    let refresh = "Refresh the Pacman mirrorlist with Reflector.";
    let preview = success(run(home.path(), &["install", "--dry-run"]));
    assert!(preview.contains(refresh));
    let skipped = success(run(
        home.path(),
        &["install", "--dry-run", "--skip-mirrors"],
    ));
    assert!(!skipped.contains(refresh));
    assert!(skipped.contains("Seed mirrorlist if unconfigured"));
    assert!(
        !run(
            home.path(),
            &["update", "--skip-mirrors", "--refresh-mirrors"]
        )
        .status
        .success()
    );
}

#[test]
fn update_uses_saved_revision_and_preserves_local_scale_on_validation_failure() {
    // Git sync and builds are covered by tests/update.sh. The CLI only applies.
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let repo = home.join("dotfiles");
    fs::create_dir(&repo).unwrap();
    fs::write(repo.join("snapshot.json"), r#"{"format":0,"files":[]}"#).unwrap();
    let pending = home.join(".local/state/arch/update-base");
    let monitor = home.join(".config/hypr/user_configs/monitors.lua");
    let rule = "hl.monitor({ output = 'eDP-1', scale = 1.2 })";
    let base = "a".repeat(40);
    fs::create_dir_all(pending.parent().unwrap()).unwrap();
    fs::create_dir_all(monitor.parent().unwrap()).unwrap();
    fs::write(&pending, &base).unwrap();
    fs::write(&monitor, rule).unwrap();
    script(home, "git", r#"echo "$*" >> "$HOME/steps""#);
    script(home, "cargo", r#"echo build >> "$HOME/steps""#);
    let result = command(home, &["update"])
        .env("ARCH_REPO", repo)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("Unsupported snapshot format"));
    assert_eq!(
        fs::read_to_string(home.join("steps")).unwrap(),
        format!("ls-tree -rz --end-of-options {base} -- .config\n")
    );
    assert_eq!(fs::read_to_string(pending).unwrap(), base);
    assert_eq!(fs::read_to_string(monitor).unwrap(), rule);
}

#[test]
fn settings_update_runs_the_terminal_outside_the_notification_service() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("test home");
    fs::create_dir_all(home.join("dotfiles")).unwrap();
    let installer = home.join("dotfiles/install.sh");
    fs::write(&installer, "exit 1").unwrap();
    script(
        &home,
        "rofi",
        r#"i=0
while IFS= read -r row; do
    if [ "$row" = "Update Dotfiles" ]; then echo "$i"; exit 0; fi
    i=$((i+1))
done
exit 1"#,
    );
    script(&home, "ghostty", "exit 1");
    script(&home, "systemd-run", r#"printf '%s\n' "$@" > "$HOME/args""#);
    success(
        command(&home, &["settings"])
            .env_remove("TERMINAL")
            .output()
            .unwrap(),
    );
    assert_eq!(
        fs::read_to_string(home.join("args")).unwrap(),
        format!(
            "--user\n--scope\n--collect\n--quiet\n--\nghostty\n-e\n/usr/bin/bash\n{}\n--update-if-needed\n",
            installer.display()
        )
    );
}

#[test]
fn ssh_management_protocol_never_starts_the_terminal() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;

    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    script(
        home,
        "alacritty",
        r#"printf launched >> "$HOME/terminal-args""#,
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_arch"))
        .arg("__ssh-ui")
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("XDG_RUNTIME_DIR", home)
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}/no-test-bus", home.display()),
        )
        .env("PATH", home.join("tools"))
        .env_remove("ARCH_REPO")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut events = BufReader::new(child.stdout.take().unwrap()).lines();
    use serde_json::json;
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&events.next().unwrap().unwrap()).unwrap()["event"],
        "state"
    );
    let mut request = |value: serde_json::Value, expected: &str| {
        writeln!(stdin, "{value}").unwrap();
        let event: serde_json::Value =
            serde_json::from_str(&events.next().unwrap().unwrap()).unwrap();
        assert_eq!(event["event"], expected, "{event}");
        assert!(!home.join("terminal-args").exists());
    };
    request(json!({"op":"terminal_options"}), "error");
    request(
        json!({"op":"unlock","master":"fixture","confirm":"fixture"}),
        "state",
    );
    request(
        json!({"op":"save_host","name":"test","hostname":"example.test","user":"deploy","auth":"password","password":"fixture-ssh-password"}),
        "state",
    );
    request(
        json!({"op":"save_host","source":"test","name":"test","hostname":"edited.example.test","user":"deploy","auth":"password"}),
        "state",
    );
    request(
        json!({"op":"save_host","source":"test","duplicate":true,"name":"copy","hostname":"edited.example.test","user":"deploy","auth":"password"}),
        "state",
    );
    request(
        json!({"op":"save_settings","defaultPort":"22","autoLockSeconds":0,"terminal":"alacritty","lockOnConnect":true}),
        "state",
    );
    request(json!({"op":"delete_host","name":"copy"}), "state");
    request(json!({"op":"lock"}), "state");
    let path = home.join(".local/share/arch-ssh/hosts-v1.json");
    let before = fs::read(&path).unwrap();
    for locked in [
        json!({"op":"terminal_options"}),
        json!({"op":"save_host","name":"test","hostname":"new.example.test","auth":"key"}),
        json!({"op":"delete_host","name":"test"}),
        json!({"op":"save_settings","defaultPort":"23","autoLockSeconds":0,"terminal":"auto","lockOnConnect":false}),
        json!({"op":"change_master","current":"fixture","next":"new-fixture","confirm":"new-fixture"}),
    ] {
        request(locked, "error");
    }
    request(json!({"op":"connect","name":"test"}), "need_master");
    assert_eq!(fs::read(path).unwrap(), before);

    request(json!({"op":"unlock","master":"fixture"}), "state");
    request(json!({"op":"refresh"}), "state");
    writeln!(stdin, "{}", json!({"op":"quit"})).unwrap();
    assert!(child.wait().unwrap().success());
    assert!(!home.join("terminal-args").exists());
}
