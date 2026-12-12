use super::*;
mod calendar;
mod connectivity;
mod popup_latency;
mod popup_session;
mod spotlight_chrome;
mod spotlight_lifecycle;
mod tst_sddm;
mod workspace_layout;

fn inject(path: &Path, source: &str, harness: &str) {
    fs::write(
        path,
        format!(
            "{}\n{harness}\n}}",
            source.trim_end().strip_suffix('}').unwrap()
        ),
    )
    .unwrap();
}
pub(super) fn qs(path: &Path) -> Command {
    let mut cmd = Command::new("timeout");
    cmd.args(["-k", "2", "15", "qs", "--no-color", "-p"])
        .arg(path);
    cmd
}
pub(super) fn render(cmd: &mut Command, marker: &str) -> String {
    let out = cmd.output().unwrap();
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{log}");
    check_log(&log, marker);
    log
}
fn check_log(log: &str, marker: &str) {
    assert!(
        log.contains(marker)
            && ![
                "Failed to load",
                "Binding loop",
                "ReferenceError",
                "TypeError",
                "Cannot assign",
                "Unable to assign",
                "Error:"
            ]
            .iter()
            .any(|s| log.contains(s)),
        "{log}"
    );
}
fn spotlight(dir: &Path, name: &str) -> String {
    let src = Path::new(ROOT).join(".config/quickshell").join(name);
    for entry in fs::read_dir(&src).unwrap() {
        let path = entry.unwrap().path();
        let dest = dir.join(path.file_name().unwrap());
        if path.ends_with("SpotlightPopup.qml") {
            fs::write(
                dest,
                read(path)
                    .replace("active: popup.opened && popup.visible", "active: false")
                    .replace("active: popup.visible", "active: false")
                    .replace(
                        "opened && visible ? WlrKeyboardFocus.OnDemand : WlrKeyboardFocus.None",
                        "WlrKeyboardFocus.None",
                    ),
            )
            .unwrap();
        } else if path.is_symlink() {
            symlink(path.canonicalize().unwrap(), dest).unwrap();
        }
    }
    let mut source = read(src.join("shell.qml"));
    for id in ["launcher", "workspaceLayout", "search", "wallpaper", "ssh"] {
        source = source.replace(&format!("name: \"{id}\""), &format!("name: \"qa-{id}\""));
    }
    source
}
mod backend;
