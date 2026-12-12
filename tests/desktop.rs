//! Run external and graphical checks with a desktop session available.
//! `cargo test --test desktop -- --include-ignored --test-threads=1`
//! The live mpv check opens a temporary fullscreen window.
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::{
        fs::{PermissionsExt, symlink},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::tempdir;
mod calendar_service;
mod icons;
mod mpv;
mod notifications;
mod qml;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
const ARCH: &str = env!("CARGO_BIN_EXE_arch");
fn read(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path.as_ref()).unwrap_or_else(|e| panic!("{}: {e}", path.as_ref().display()))
}
fn parse(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}
fn sleep(ms: u64) {
    thread::sleep(Duration::from_millis(ms))
}
fn run(cmd: &mut Command) -> String {
    let out = cmd.output().unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{cmd:?} {:?}\n{log}", out.status);
    String::from_utf8(out.stdout).unwrap()
}
struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn script(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}
fn copy(src: impl AsRef<Path>, dest: &Path) {
    run(Command::new("cp").arg("-rL").arg(src.as_ref()).arg(dest));
}
fn icons_at(config: &Path) {
    fs::create_dir_all(config.join("arch")).unwrap();
    symlink(
        Path::new(ROOT).join("assets/icons"),
        config.join("arch/icons"),
    )
    .unwrap();
}

use gio::glib::{self, variant::ToVariant};
fn bus_name(bus: &gio::DBusConnection, name: &str, acquire: bool) {
    let args = if acquire {
        (name, 0u32).to_variant()
    } else {
        (name,).to_variant()
    };
    let result = bus
        .call_sync(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            if acquire {
                "RequestName"
            } else {
                "ReleaseName"
            },
            Some(&args),
            None,
            gio::DBusCallFlags::NONE,
            3000,
            gio::Cancellable::NONE,
        )
        .unwrap();
    assert_eq!(result.child_get::<u32>(0), 1);
}
fn private_session(test: &str, seconds: u32, scenario: fn(&Path)) {
    if let Ok(home) = env::var("ARCH_TEST_PRIVATE_HOME") {
        let root = Path::new(&home);
        assert!(
            root.starts_with("/tmp")
                && root
                    .file_name()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .starts_with("arch-fixture-")
        );
        assert_eq!(home, env::var("HOME").unwrap());
        assert!(
            env::var("DBUS_SESSION_BUS_ADDRESS")
                .unwrap()
                .starts_with("unix:path=/tmp/")
        );
        scenario(root);
        return;
    }
    let tmp = tempfile::Builder::new()
        .prefix("arch-fixture-")
        .tempdir_in("/tmp")
        .unwrap();
    let root = tmp.path();
    let runtime = root.join("run");
    fs::create_dir(&runtime).unwrap();
    fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700)).unwrap();
    let mut cmd = Command::new("timeout");
    cmd.arg(seconds.to_string())
        .args(["dbus-run-session", "--"])
        .arg(env::current_exe().unwrap())
        .args(["--ignored", "--exact", test, "--nocapture"])
        .env_clear()
        .env("HOME", root)
        .env("ARCH_TEST_PRIVATE_HOME", root)
        .env("XDG_RUNTIME_DIR", runtime)
        .env("GIO_USE_VFS", "local")
        .env("PATH", "/usr/bin:/bin")
        .env("ARCH_CALENDAR_CLIENT_FILE", root.join("client.json"))
        .env("https_proxy", "http://127.0.0.1:1");
    if test.starts_with("notifications::") {
        let home = PathBuf::from(env::var_os("HOME").unwrap());
        for (key, path) in [("CARGO_HOME", ".cargo"), ("RUSTUP_HOME", ".rustup")] {
            cmd.env(
                key,
                env::var_os(key).unwrap_or_else(|| home.join(path).into_os_string()),
            );
        }
        cmd.env("PATH", env::var_os("PATH").unwrap())
            .env(
                "WAYLAND_DISPLAY",
                PathBuf::from(env::var_os("XDG_RUNTIME_DIR").unwrap())
                    .join(env::var_os("WAYLAND_DISPLAY").unwrap()),
            )
            .env("GTK_A11Y", "none")
            .env("NO_AT_BRIDGE", "1")
            .env("GTK_USE_PORTAL", "0");
    }
    assert!(run(&mut cmd).contains("1 passed"));
}
