//! Exercise native workflows with isolated homes and fake external tools.
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};
fn tool(home: &Path, name: &str, body: &str) {
    let path = home.join("tools").join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}
fn command(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_arch"));
    command
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("XDG_RUNTIME_DIR", home)
        .env("PATH", home.join("tools"))
        .env(
            "DP_STORE_FILE",
            home.join("config/hypr/user_configs/display-layouts.json"),
        )
        .env(
            "DP_MONITORS_LUA",
            home.join("config/hypr/user_configs/monitors.lua"),
        )
        .env("DP_VERIFY_ATTEMPTS", "1")
        .env_remove("DP_RUNTIME_DIR")
        .env_remove("ARCH_REPO")
        .env("DP_LID_STATE", "open");
    command
}
fn run(home: &Path, args: &[&str]) -> Output {
    command(home).args(args).output().unwrap()
}
fn success(out: Output) -> String {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}
fn save(home: &Path, name: &str, contents: &str) {
    let path = home.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}
fn fixture(home: &Path, external_active: bool) {
    let live = json!([{"name":"eDP-1","width":1920,"height":1080,"refreshRate":60.,"scale":1.,"transform":0,"x":0,"y":0,"disabled":false,"focused":true},{"name":"DP-1","width":1920,"height":1080,"refreshRate":60.,"scale":1.,"transform":0,"x":0,"y":0,"disabled":!external_active}]);
    save(home, "monitors.json", &live.to_string());
    let layout = json!({"monitors":[{"identity":"eDP-1","port":"eDP-1","enabled":false,"mode":"","scale":1.},{"identity":"DP-1","port":"DP-1","enabled":true,"mode":"1920x1080@60","scale":1.,"x":0,"y":0}],"primary":"DP-1","waybar":{"mode":"all"}});
    save(home,"config/hypr/user_configs/display-layouts.json",&json!({"version":1,"fingerprints":{"DP-1 + eDP-1":{"default":"Work","layouts":{"Work":layout}}}}).to_string());
    tool(
        home,
        "hyprctl",
        r#"printf '%s\n' "$*" >> "$HOME/requests"
case "$*" in
  '-j monitors all') while IFS= read -r line || [ -n "$line" ]; do printf '%s\n' "$line"; done < "$HOME/monitors.json";;
  eval*) printf 'ok\n';;
  *) exit 9;;
esac"#,
    );
    tool(home, "systemd-run", "exit 0");
}
#[test]
fn display_failure_never_disables_a_monitor() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    fixture(home, false);
    let result = run(home, &["displayprofile", "--", "Work"]);
    assert!(!result.status.success());
    let requests = fs::read_to_string(home.join("requests")).unwrap();
    assert!(requests.contains("disabled = false"));
    assert!(!requests.contains("disabled = true"));
    assert!(!home.join("config/hypr/user_configs/monitors.lua").exists());
}
#[test]
fn display_enable_verify_disable_order_and_user_rules_are_preserved() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    fixture(home, true);
    let original =
        "-- My own rules\nhl.monitor({ output = 'eDP-1', mode = 'preferred', scale = 1.2 })\n";
    save(home, "config/hypr/user_configs/monitors.lua", original);
    success(run(home, &["displayprofile", "--", "Work"]));
    let requests = fs::read_to_string(home.join("requests")).unwrap();
    let enable = requests.find("disabled = false").unwrap();
    let verify = requests[enable..].find("-j monitors all").unwrap() + enable;
    let disable = requests.find("disabled = true").unwrap();
    assert!(enable < verify && verify < disable);
    assert_eq!(
        fs::read_to_string(home.join("config/hypr/user_configs/monitors.lua")).unwrap(),
        original
    );
}
#[test]
fn display_dry_run_does_not_write_or_issue_eval() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    fixture(home, true);
    let before = fs::read(home.join("config/hypr/user_configs/display-layouts.json")).unwrap();
    let out = success(run(home, &["displayprofile", "--dry-run", "--", "Work"]));
    assert!(out.contains("Disable after verification"));
    assert!(
        !fs::read_to_string(home.join("requests"))
            .unwrap()
            .contains("eval")
    );
    assert!(!home.join("arch-display-profile.lock").exists());
    assert!(!home.join("kooldots-display-profiles").exists());
    assert_eq!(
        fs::read(home.join("config/hypr/user_configs/display-layouts.json")).unwrap(),
        before
    );
}
#[test]
fn malformed_and_future_display_stores_are_not_overwritten() {
    for data in [
        "broken".to_owned(),
        json!({"version":2,"fingerprints":{}}).to_string(),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        fixture(home, true);
        save(home, "config/hypr/user_configs/display-layouts.json", &data);
        assert!(
            !run(home, &["displayprofile", "capture", "--", "Work"])
                .status
                .success()
        );
        assert_eq!(
            fs::read_to_string(home.join("config/hypr/user_configs/display-layouts.json")).unwrap(),
            data
        );
        assert!(
            !fs::read_to_string(home.join("requests"))
                .unwrap()
                .contains("eval")
        );
    }
}
#[test]
fn all_disabled_saved_layout_is_refused_before_eval() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    fixture(home, true);
    let path = home.join("config/hypr/user_configs/display-layouts.json");
    let mut data: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    data["fingerprints"]["DP-1 + eDP-1"]["layouts"]["Work"]["monitors"][1]["enabled"] =
        json!(false);
    fs::write(&path, data.to_string()).unwrap();
    assert!(
        !run(home, &["displayprofile", "--", "Work"])
            .status
            .success()
    );
    assert!(
        !fs::read_to_string(home.join("requests"))
            .unwrap()
            .contains("eval")
    );
}
#[test]
fn screenshot_cancel_does_not_capture_or_write_files() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    tool(home, "slurp", "exit 1");
    tool(home, "grim", "echo called > \"$HOME/unsafe\"");
    success(run(home, &["screenshot", "--area"]));
    assert!(!home.join("unsafe").exists());
    assert!(!home.join("Pictures").exists());
}
#[test]
fn screenshot_bytes_and_paths_are_passed_without_a_shell() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    tool(home, "slurp", "printf '0,0 100x80\\n'");
    tool(
        home,
        "grim",
        "printf '%s\\n' \"$*\" > \"$HOME/grim-args\"; printf 'PNG-test-bytes'",
    );
    tool(
        home,
        "wl-copy",
        "while IFS= read -r line || [ -n \"$line\" ]; do printf '%s' \"$line\"; done > \"$HOME/clipboard\"",
    );
    let folder = home.join("screenshots ; literal");
    success(run(
        home,
        &[
            "hyprshot",
            "-m",
            "region",
            "-o",
            folder.to_str().unwrap(),
            "-f",
            "space $value.png",
            "--silent",
        ],
    ));
    assert_eq!(
        fs::read(folder.join("space $value.png")).unwrap(),
        b"PNG-test-bytes"
    );
    assert_eq!(fs::read(home.join("clipboard")).unwrap(), b"PNG-test-bytes");
    assert_eq!(
        fs::read_to_string(home.join("grim-args")).unwrap().trim(),
        "-g 0,0 100x80 -"
    );
}
#[test]
fn one_shot_rainbow_is_native_and_rejects_unknown_arguments() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    tool(
        home,
        "hyprctl",
        "printf '%s\\n' \"$*\" > \"$HOME/request\"; echo ok",
    );
    success(run(home, &["rainbowborders-low-cpu", "--run-once"]));
    let request = fs::read_to_string(home.join("request")).unwrap();
    assert!(request.starts_with("eval hl.config"));
    assert!(request.contains("colors = {"));
    assert!(
        !run(home, &["rainbowborders-low-cpu", "--bad"])
            .status
            .success()
    );
}
#[test]
fn whitesur_files_only_installs_native_icons_without_running_shell_tools() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    success(run(
        home,
        &["apply-whitesur", "--files-only", home.to_str().unwrap()],
    ));
    let index = fs::read_to_string(home.join(".local/share/icons/WhiteSur-dark-color/index.theme"))
        .unwrap();
    assert!(index.contains("Context=Applications"));
    assert!(
        fs::symlink_metadata(home.join(".local/share/icons/WhiteSur-dark-color/apps"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
}

#[test]
fn native_event_reader_keeps_partial_lines_across_timeouts_and_stops_on_sigterm() {
    use std::io::Write;
    use std::os::unix::net::UnixListener;
    use std::time::{Duration, Instant};
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let path = home.join("hypr/test/.socket2.sock");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let listener = UnixListener::bind(path).unwrap();
    listener.set_nonblocking(true).unwrap();
    tool(home, "gdbus", "printf \"('keyboard-us', 'English')\\n\"");
    let output = fs::File::create(home.join("events-output")).unwrap();
    let mut child = command(home)
        .args(["hypreventwatch", "--keyboard"])
        .env("HYPRLAND_INSTANCE_SIGNATURE", "test")
        .stdout(output)
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut connected = None;
    while Instant::now() < deadline {
        if let Ok((stream, _)) = listener.accept() {
            connected = Some(stream);
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if let Some(mut stream) = connected {
        stream.write_all(b"activelay").unwrap();
        std::thread::sleep(Duration::from_millis(650));
        stream.write_all(b"out>>test,us\n").unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if fs::read_to_string(home.join("events-output"))
                .unwrap()
                .lines()
                .count()
                >= 2
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = Command::new("/bin/kill")
            .args(["-TERM", &child.id().to_string()])
            .status();
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut stopped = false;
        while Instant::now() < deadline {
            if child.try_wait().unwrap().is_some() {
                stopped = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if !stopped {
            let _ = child.kill();
        }
        let _ = child.wait();
        assert!(stopped, "native event watcher did not stop after SIGTERM");
        assert_eq!(
            fs::read_to_string(home.join("events-output"))
                .unwrap()
                .lines()
                .count(),
            2
        );
    } else {
        let _ = child.kill();
        let _ = child.wait();
        panic!("native event watcher did not connect");
    }
}

#[test]
fn web_search_toggles_its_own_popup_and_opens_only_nonempty_queries() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    tool(
        home,
        "qs",
        r#"printf '%s\n' "$*" >> "$HOME/qs-calls"
if [ "$1" = kill ]; then
    if [ -f "$HOME/search-open" ]; then
        /bin/rm "$HOME/search-open"
        exit 0
    fi
    exit 1
fi
: > "$HOME/search-open""#,
    );
    tool(
        home,
        "pkill",
        r#"printf '%s\n' "$*" >> "$HOME/pkill-calls""#,
    );
    tool(home, "hyprctl", "exit 1");
    tool(home, "xdg-mime", "printf 'brave-browser.desktop\\n'");
    tool(home, "xdg-open", r#"printf '%s' "$1" > "$HOME/opened-url""#);

    let popup = home.join("config/quickshell/web_search/shell.qml");
    for expected_open in [true, false, true] {
        success(run(home, &["rofisearch"]));
        assert_eq!(home.join("search-open").exists(), expected_open);
        assert!(!home.join("opened-url").exists());
    }
    let calls = fs::read_to_string(home.join("qs-calls")).unwrap();
    assert_eq!(
        calls.lines().collect::<Vec<_>>(),
        [
            format!("kill -p {}", popup.display()),
            format!("-n -p {}", popup.display()),
            format!("kill -p {}", popup.display()),
            format!("kill -p {}", popup.display()),
            format!("-n -p {}", popup.display()),
        ]
    );
    assert_eq!(
        fs::read_to_string(home.join("pkill-calls")).unwrap(),
        "-x rofi\n-x rofi\n"
    );
    success(run(home, &["rofisearch", "--query", "rust & gtk #1"]));
    assert_eq!(
        fs::read_to_string(home.join("opened-url")).unwrap(),
        "https://www.google.com/search?q=rust%20%26%20gtk%20%231"
    );
    fs::remove_file(home.join("opened-url")).unwrap();
    for query in ["", "   "] {
        success(run(home, &["rofisearch", "--query", query]));
        assert!(!home.join("opened-url").exists());
    }
    for args in [
        vec!["rofisearch", "--query"],
        vec!["rofisearch", "--invalid"],
        vec!["rofisearch", "--query", "a", "b"],
    ] {
        assert!(!run(home, &args).status.success());
    }
    assert_eq!(fs::read_to_string(home.join("qs-calls")).unwrap(), calls);
    assert!(!home.join("opened-url").exists());
}

#[test]
fn wallpaper_menu_uses_current_shared_waybar_theme_without_changing_wallpaper() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let css = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join(".config/hypr/waybar/style.css"),
    )
    .unwrap();
    save(home, "config/hypr/waybar/style.css", &css);
    save(
        home,
        "Pictures/wallpapers/sample.png",
        "unused by the cancelled menu",
    );
    tool(
        home,
        "hyprctl",
        r#"printf '[{"name":"eDP-1","focused":true}]'"#,
    );
    tool(
        home,
        "rofi",
        r#"printf '%s\000' "$@" > "$HOME/rofi-args"
exit 1"#,
    );
    tool(
        home,
        "awww",
        r#"if [ "$1" = img ]; then : > "$HOME/wallpaper-changed"; fi; exit 1"#,
    );
    for accent in ["#f02468", "#12ab34"] {
        save(
            home,
            "config/hypr/waybar/style.css",
            &format!("{css}\n@define-color waybar_accent {accent};\n"),
        );
        success(run(home, &["wallpaperselect"]));
        let args = fs::read(home.join("rofi-args")).unwrap();
        let args: Vec<_> = args
            .split(|b| *b == 0)
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .collect();
        let theme = &args[args.iter().position(|a| a == "-theme-str").unwrap() + 1];
        assert!(theme.contains("inputbar { padding: 8px 16px; }"));
        assert!(theme.contains("footer { padding: 4px 16px;"));
        assert!(theme.contains("element selected.normal"));
        assert!(theme.contains(if accent == "#f02468" {
            "rgba(240, 36, 104"
        } else {
            "rgba(18, 171, 52"
        }));
        assert!(!home.join("wallpaper-changed").exists());
    }
}
