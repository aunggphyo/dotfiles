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
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}/no-test-bus", home.display()),
        )
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("XDG_RUNTIME_DIR", home)
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_DATA_DIRS", home.join("data"))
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

#[test]
fn workspace_layout_menu_opens_quickshell_without_changing_layout() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    tool(
        home,
        "qs",
        r#"[ "$1" = ipc ] && exit 1
printf '%s\n' "$@" > "$HOME/menu-args""#,
    );
    tool(home, "hyprctl", "exit 9");
    success(run(home, &["hyprlayoutmodule", "--menu"]));
    assert_eq!(
        fs::read_to_string(home.join("menu-args")).unwrap(),
        format!(
            "-d\n-n\n-p\n{}\n",
            home.join("config/quickshell/workspace_layout/shell.qml")
                .display()
        )
    );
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
        "-l 1 -g 0,0 100x80 -"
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
    tool(
        home,
        "hyprctl",
        r#"printf '%s\n' '{"tiledLayout":"dwindle"}'"#,
    );
    let output = fs::File::create(home.join("events-output")).unwrap();
    let mut child = command(home)
        .args(["hypreventwatch", "--layout"])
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
        stream.write_all(b"work").unwrap();
        std::thread::sleep(Duration::from_millis(650));
        stream.write_all(b"space>>2\n").unwrap();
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
if [ "$1" = ipc ]; then
    [ -f "$HOME/search-ready" ] || exit 1
    if [ -f "$HOME/search-open" ]; then /bin/rm "$HOME/search-open"; else : > "$HOME/search-open"; fi
    exit 0
fi
if [ "$1" = kill ]; then
    if [ -f "$HOME/search-open" ]; then
        /bin/rm "$HOME/search-open"
        exit 0
    fi
    exit 1
fi
: > "$HOME/search-ready"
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
            format!("ipc -p {} call search toggle", popup.display()),
            format!("kill -p {}", popup.display()),
            format!("-n -p {}", popup.display()),
            format!("ipc -p {} call search toggle", popup.display()),
            format!("ipc -p {} call search toggle", popup.display()),
        ]
    );
    assert_eq!(
        fs::read_to_string(home.join("pkill-calls")).unwrap(),
        "-x rofi\n"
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
    let css =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(".config/waybar/style.css"))
            .unwrap();
    save(home, "config/waybar/style.css", &css);
    save(
        home,
        "config/waybar/radius.css",
        include_str!("../.config/waybar/radius.css"),
    );
    save(
        home,
        "config/waybar/popup.css",
        include_str!("../.config/waybar/popup.css"),
    );
    save(
        home,
        "config/waybar/appearance.css",
        include_str!("../.config/waybar/appearance.css"),
    );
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
            "config/waybar/style.css",
            &format!("{css}\n@define-color waybar_accent {accent};\n"),
        );
        success(run(home, &["wallpaperselect"]));
        let args = fs::read(home.join("rofi-args")).unwrap();
        let args: Vec<_> = args
            .split(|b| *b == 0)
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .collect();
        let theme = &args[args.iter().position(|a| a == "-theme-str").unwrap() + 1];
        assert!(theme.contains(r#"entry { font: "JetBrainsMono Nerd Font 15px";"#));
        assert!(theme.contains("background-color: transparent; border-color:"));
        assert!(theme.contains("footer { border-color:"));
        assert!(theme.contains("element selected.normal"));
        assert!(theme.contains(if accent == "#f02468" {
            "rgba(240, 36, 104"
        } else {
            "rgba(18, 171, 52"
        }));
        assert!(!home.join("wallpaper-changed").exists());
    }
}

#[test]
#[ignore = "invoked as the wallpaper picker subprocess"]
fn wallpaper_picker_fixture() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    let Some(socket) = std::env::var_os("ARCH_WALLPAPER_SOCKET") else {
        return;
    };
    assert_eq!(
        std::env::var("ARCH_WALLPAPER_TITLE").unwrap(),
        "Lock screen wallpaper"
    );
    let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
    let mut connection = UnixStream::connect(socket).unwrap();
    let mut line = String::new();
    BufReader::new(&connection).read_line(&mut line).unwrap();
    let model: Value = serde_json::from_str(&line).unwrap();
    save(&home, "model.json", &model.to_string());
    if home.join("apply").exists() {
        writeln!(connection, "{}", json!({"index":1,"preview":false})).unwrap();
    }
}

#[test]
fn wallpaper_picker_keeps_the_selected_path_and_honors_cancel() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    save(home, "config/quickshell/wallpaper_picker/shell.qml", "");
    save(home, "Pictures/wallpapers/a.png", "first image");
    save(home, "Pictures/wallpapers/b #.png", "selected image");
    tool(
        home,
        "hyprctl",
        r#"printf '[{"name":"eDP-1","focused":true}]'"#,
    );
    let picker = std::env::current_exe().unwrap();
    std::os::unix::fs::symlink(picker, home.join("tools/picker")).unwrap();
    tool(
        home,
        "qs",
        "exec picker --exact wallpaper_picker_fixture --ignored",
    );
    let destination = home.join("config/hypr/wallpaper_effects/.wallpaper_lock");
    success(run(home, &["hyprlockwallpaperselect"]));
    assert!(!destination.exists());
    save(home, "apply", "");
    success(run(home, &["hyprlockwallpaperselect"]));
    assert_eq!(fs::read_to_string(destination).unwrap(), "selected image");
    let model: Value = serde_json::from_slice(&fs::read(home.join("model.json")).unwrap()).unwrap();
    assert_eq!(model["items"][1]["name"], "b #.png");
    assert!(
        model["items"][1]["key"]
            .as_str()
            .unwrap()
            .ends_with("/b #.png")
    );
}

#[test]
fn screenshot_feedback_does_not_wait_for_clipboard_owner_sound_or_notification_actions() {
    use std::process::Stdio;
    use std::time::{Duration, Instant};
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    save(home, "expected", "PNG-test-bytes");
    save(home, "config/hypr/sounds/screenshot.ogg", "sound fixture");
    tool(home, "grim", "printf 'PNG-test-bytes'");
    tool(
        home,
        "paplay",
        r#": > "$HOME/sound-started"
while [ ! -f "$HOME/release-background" ]; do /bin/sleep 0.01; done
: > "$HOME/sound-finished""#,
    );
    tool(
        home,
        "notify-send",
        r#"for last do :; done
case "$last" in */*) exit 9 ;; esac
/bin/cmp "$HOME/expected" "$HOME/Pictures/Screenshots/$last" || exit 9
printf '42\n'
: > "$HOME/notification-ready"
while [ ! -f "$HOME/release-background" ]; do /bin/sleep 0.01; done
printf 'action1\n'"#,
    );
    tool(
        home,
        "xdg-open",
        r#"printf '%s' "$1" > "$HOME/opened-path""#,
    );
    tool(
        home,
        "wl-copy",
        r#"/bin/cat > "$HOME/clipboard"
: > "$HOME/clipboard-started"
while [ ! -f "$HOME/release-copy" ]; do /bin/sleep 0.01; done
(while [ ! -f "$HOME/release-background" ]; do /bin/sleep 0.01; done
: > "$HOME/clipboard-owner-finished") &
exit 0"#,
    );
    let log = fs::File::create(home.join("capture-stderr")).unwrap();
    let mut capture = command(home)
        .args(["screenshot", "--now"])
        .stdout(Stdio::piped())
        .stderr(Stdio::from(log))
        .spawn()
        .unwrap();
    let mut output_reader = None;
    let result = || {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if ["clipboard-started", "notification-ready"]
                .iter()
                .all(|name| home.join(name).exists())
            {
                assert!(capture.try_wait().unwrap().is_none());
                fs::write(home.join("release-copy"), "").unwrap();
                // The wl-copy owner and action listener stay alive.
                // They must not keep the capture command or its output pipe open.
                while Instant::now() < deadline {
                    if let Some(status) = capture.try_wait().unwrap() {
                        assert!(status.success());
                        let mut stdout = capture.stdout.take().unwrap();
                        let (sender, receiver) = std::sync::mpsc::channel();
                        output_reader = Some(std::thread::spawn(move || {
                            use std::io::Read;
                            let mut bytes = vec![];
                            stdout.read_to_end(&mut bytes).unwrap();
                            let _ = sender.send(bytes);
                        }));
                        let bytes = receiver
                            .recv_timeout(Duration::from_secs(1))
                            .expect("A background child inherited the screenshot output pipe");
                        assert!(bytes.is_empty());
                        assert_eq!(fs::read(home.join("clipboard")).unwrap(), b"PNG-test-bytes");
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                panic!("Screenshot waited for a background feedback/clipboard process");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("Feedback did not start while clipboard copying was blocked");
    };
    let checked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(result));
    fs::write(home.join("release-copy"), "").unwrap();
    fs::write(home.join("release-background"), "").unwrap();
    if capture.try_wait().unwrap().is_none() {
        let _ = capture.kill();
    }
    let _ = capture.wait();
    let deadline = Instant::now() + Duration::from_secs(5);
    let finished = || {
        ["opened-path", "clipboard-owner-finished"]
            .iter()
            .all(|name| home.join(name).exists())
    };
    while !finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    if let Some(reader) = output_reader {
        reader.join().unwrap();
    }
    assert!(home.join("opened-path").exists(), "Open action was lost");
    assert!(finished(), "Background test processes did not finish");
    assert!(!home.join("sound-started").exists(), "No external player");
    if let Err(panic) = checked {
        std::panic::resume_unwind(panic);
    }
}

#[test]
fn screenshot_notification_worker_preserves_open_and_delete_actions() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    tool(home, "notify-send", "printf '77\\naction1\\n'");
    tool(home, "xdg-open", r#"printf '%s' "$1" > "$HOME/opened""#);
    let path = home.join("literal $name ; image.png");
    fs::write(&path, b"saved-image").unwrap();
    success(run(home, &["__screenshot-notify", path.to_str().unwrap()]));
    assert_eq!(
        fs::read_to_string(home.join("opened")).unwrap(),
        path.to_str().unwrap()
    );
    tool(home, "notify-send", "printf '77\\nfolder\\n'");
    success(run(home, &["__screenshot-notify", path.to_str().unwrap()]));
    assert_eq!(
        fs::read_to_string(home.join("opened")).unwrap(),
        home.to_str().unwrap()
    );
    tool(home, "notify-send", "printf '78\\naction2\\n'");
    success(run(home, &["__screenshot-notify", path.to_str().unwrap()]));
    assert!(!path.exists());
}

#[test]
fn screenshot_failure_and_empty_capture_never_emit_success_feedback() {
    for grim in ["printf 'capture failed' >&2; exit 2", "exit 0"] {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        tool(home, "grim", grim);
        for name in ["wl-copy", "notify-send", "paplay"] {
            tool(home, name, r#": > "$HOME/unsafe-feedback""#);
        }
        assert!(!run(home, &["screenshot", "--now"]).status.success());
        assert!(!home.join("unsafe-feedback").exists());
        assert!(!home.join("Pictures").exists());
    }
}

#[test]
fn screenshot_raw_clipboard_only_and_annotation_keep_their_output_contracts() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    tool(home, "slurp", "printf '0,0 100x80\\n'");
    tool(home, "grim", "printf 'PNG-test-bytes'");
    tool(home, "wl-copy", r#"/bin/cat > "$HOME/clipboard""#);
    tool(home, "swappy", r#"/bin/cat "$2" > "$HOME/annotated-input""#);
    let raw = run(home, &["hyprshot", "-m", "region", "--raw"]);
    assert!(raw.status.success());
    assert_eq!(raw.stdout, b"PNG-test-bytes");
    assert!(!home.join("clipboard").exists());
    success(run(
        home,
        &["hyprshot", "-m", "region", "--clipboard-only", "--silent"],
    ));
    assert_eq!(fs::read(home.join("clipboard")).unwrap(), b"PNG-test-bytes");
    assert!(!home.join("Pictures").exists());
    success(run(home, &["screenshot", "--swappy"]));
    assert_eq!(
        fs::read(home.join("annotated-input")).unwrap(),
        b"PNG-test-bytes"
    );
    assert!(!home.join("Pictures").exists());
}

#[test]
fn screenshot_save_failure_never_starts_clipboard_or_success_feedback() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    tool(home, "slurp", "printf '0,0 100x80\\n'");
    tool(home, "grim", "printf 'PNG-test-bytes'");
    save(home, "config/hypr/sounds/screenshot.ogg", "sound fixture");
    for name in ["wl-copy", "notify-send", "paplay"] {
        tool(home, name, r#": > "$HOME/unsafe-feedback""#);
    }
    let dir = home.join("a-file-not-a-directory");
    fs::write(&dir, "preserve me").unwrap();
    assert!(
        !run(
            home,
            &["hyprshot", "-m", "region", "-o", dir.to_str().unwrap()]
        )
        .status
        .success()
    );
    assert!(!home.join("unsafe-feedback").exists());
    assert_eq!(fs::read_to_string(dir).unwrap(), "preserve me");
}

#[test]
fn startup_batches_preserve_argv_and_share_readiness_across_lists() {
    use std::{
        io::{Read, Write},
        os::unix::net::UnixListener,
    };
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let instance = home.join("hypr/test");
    fs::create_dir_all(&instance).unwrap();
    let _display = UnixListener::bind(home.join("wayland-9")).unwrap();
    let ipc = UnixListener::bind(instance.join(".socket.sock")).unwrap();
    let server = std::thread::spawn(move || {
        let (mut client, _) = ipc.accept().unwrap();
        let mut request = String::new();
        client.read_to_string(&mut request).unwrap();
        assert_eq!(request, "j/monitors");
        client.write_all(br#"[{"name":"panel"}]"#).unwrap();
    });
    tool(home, "record", r#"printf '%s\n' "$@" >> "$HOME/started""#);
    for group in ["system", "system", "user"] {
        let status = command(home)
            .env("HYPRLAND_INSTANCE_SIGNATURE", "test")
            .env("WAYLAND_DISPLAY", "wayland-9")
            .args([
                "__session-start",
                group,
                "2",
                "record",
                "literal $() with spaces",
            ])
            .output()
            .unwrap();
        success(status);
    }
    server.join().unwrap();
    for _ in 0..50 {
        if fs::read_to_string(home.join("started"))
            .unwrap_or_default()
            .lines()
            .count()
            == 2
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(
        fs::read_to_string(home.join("started")).unwrap(),
        "literal $() with spaces\nliteral $() with spaces\n"
    );
}

#[test]
fn scale_uses_selected_command_socket_and_propagates_compositor_rejections() {
    use std::{
        io::{Read, Write},
        os::unix::net::UnixListener,
    };
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    fs::create_dir_all(home.join("hypr/test")).unwrap();
    let listener = UnixListener::bind(home.join("hypr/test/.socket.sock")).unwrap();
    let server = std::thread::spawn(move || {
        for (expected, reply) in [
            (
                "j/monitors all",
                r#"[{"focused":true,"name":"panel","scale":1,"width":1920,"height":1200,"x":0,"y":0,"transform":0,"refreshRate":60}]"#,
            ),
            (
                "/eval hl.monitor({ output = \"panel\", scale = 1.2 })",
                "rejected",
            ),
        ] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut cmd = String::new();
            stream.read_to_string(&mut cmd).unwrap();
            assert_eq!(cmd, expected);
            stream.write_all(reply.as_bytes()).unwrap();
        }
    });
    let result = command(home)
        .env("HYPRLAND_INSTANCE_SIGNATURE", "test")
        .args(["display", "--scale", "1.2"])
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("rejected"));
    assert!(!home.join("config/hypr/user_configs/monitors.lua").exists());
    server.join().unwrap();
}

#[test]
fn wlogout_uses_focused_scale_and_ignores_an_inflight_open() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    tool(
        home,
        "hyprctl",
        r#"printf '%s\n' '[{"focused":false},{"focused":true,"width":2560,"height":1440,"scale":1.25}]' '{}' '{}'"#,
    );
    tool(home, "wlogout", r#"printf '%s\n' "$*" >> "$HOME/opened""#);
    let lock = fs::File::create(home.join("arch-wlogout.lock")).unwrap();
    lock.lock().unwrap();
    success(run(home, &["wlogout"]));
    assert!(!home.join("opened").exists());
    drop(lock);
    // No cache or icon utility is installed in this home. Preserve the CSS,
    // action layout and monitor index, including on a second open.
    for _ in 0..2 {
        success(run(home, &["wlogout"]));
    }
    let config = home.join("config/wlogout");
    let expected = format!(
        "--protocol layer-shell --no-span --primary-monitor 1 -b 3 -c 10 -r 10 -L 704 -R 704 -T 396 -B 396 -l {0}/layout -C {0}/style.css\n",
        config.display()
    );
    assert_eq!(
        fs::read_to_string(home.join("opened")).unwrap(),
        expected.repeat(2)
    );
}

#[test]
fn wlogout_centers_the_grid_on_the_waybar_output() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    tool(
        home,
        "hyprctl",
        r#"printf '%s\n' '[{"name":"A","focused":true,"x":0,"y":0,"width":1920,"height":1080,"scale":1},{"name":"B","x":-1600,"y":100,"width":1920,"height":1200,"scale":1.2}]' '{"x":-255,"y":120}' '{"B":{"levels":{"2":[{"namespace":"waybar","y":103,"w":1588,"h":37}]}}}'"#,
    );
    tool(home, "wlogout", r#"printf '%s\n' "$*" > "$HOME/opened""#);
    success(run(home, &["wlogout"]));
    let args = fs::read_to_string(home.join("opened")).unwrap();
    assert!(args.contains("--primary-monitor 1"));
    assert!(args.contains("-L 480 -R 480 -T 320 -B 320"), "{args}");
}

#[test]
fn wlogout_centers_on_a_rotated_barless_output_with_odd_dimensions() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    tool(
        home,
        "hyprctl",
        r#"printf '%s\n' '[{"focused":true,"width":1922,"height":1202,"scale":1.5,"transform":1}]' '{}' '{}'"#,
    );
    tool(home, "wlogout", r#"printf '%s\n' "$*" > "$HOME/opened""#);
    success(run(home, &["wlogout"]));
    let args = fs::read_to_string(home.join("opened")).unwrap();
    assert!(args.contains("-L 80 -R 81 -T 460 -B 461"), "{args}");
}
