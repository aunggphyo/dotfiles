use super::*;
mod qml_icons;
mod validate;
fn manifest() -> Value {
    parse(&read("assets/icons/lucide/manifest.json"))
}
pub(super) fn pixels(path: &Path) -> (usize, usize, Vec<u8>) {
    let image = gdk_pixbuf::Pixbuf::from_file(path).unwrap();
    let (width, height) = (image.width() as usize, image.height() as usize);
    let bytes = image.read_pixel_bytes();
    let mut rgb = Vec::with_capacity(width * height * 3);
    for row in bytes.chunks(image.rowstride() as usize) {
        for p in row.chunks_exact(image.n_channels() as usize).take(width) {
            rgb.extend_from_slice(&p[..3]);
        }
    }
    assert_eq!(rgb.len(), width * height * 3);
    (width, height, rgb)
}
pub(super) fn svg(path: &Path, size: usize, dir: &Path) -> Vec<u8> {
    let input = dir.join("reference.svg");
    let output = dir.join("reference.png");
    fs::write(
        &input,
        read(path)
            .replace("currentColor", "#ffffff")
            .replace("#2e3436", "#ffffff"),
    )
    .unwrap();
    run(Command::new("rsvg-convert")
        .args([
            "-w",
            &size.to_string(),
            "-h",
            &size.to_string(),
            "-b",
            "black",
            "-o",
        ])
        .arg(&output)
        .arg(input));
    let (w, h, rgb) = pixels(&output);
    assert_eq!((w, h), (size, size));
    rgb.into_iter().step_by(3).collect()
}
pub(super) fn compare(name: &str, actual: &[u8], expected: &[u8], limit: f64) {
    assert_eq!(actual.len(), expected.len());
    let ink: usize = expected.iter().map(|&v| v as usize).sum();
    assert!(ink > 0, "{name}");
    let diff: usize = actual
        .iter()
        .zip(expected)
        .map(|(a, b)| a.abs_diff(*b) as usize)
        .sum();
    let error = diff as f64 / ink as f64;
    assert!(error < limit, "{name}: {error} >= {limit}");
}
#[test]
#[ignore = "Wayland and Quickshell"]
fn load_components() {
    let tmp = tempdir().unwrap();
    let config = tmp.path();
    icons_at(config);
    for name in ["waybar", "quickshell"] {
        symlink(format!("{ROOT}/.config/{name}"), config.join(name)).unwrap();
    }
    for component in [
        "quickshell/app_launcher",
        "quickshell/ssh_manager",
        "quickshell/battery_menu",
        "waybar/calendar",
    ] {
        let out = Command::new("timeout")
            .args([
                "-k",
                "5",
                "1",
                "qs",
                "--no-color",
                "-p",
                &format!("{ROOT}/.config/{component}/shell.qml"),
            ])
            .env("QT_QPA_PLATFORM", "wayland")
            .env("XDG_CONFIG_HOME", config)
            .env("ARCH_SSH_PRELOAD", "1")
            .env("ARCH_LAUNCHER_PRELOAD", "1")
            .env(
                "PULSE_COOKIE",
                env::var_os("PULSE_COOKIE").unwrap_or_else(|| {
                    PathBuf::from(env::var_os("HOME").unwrap())
                        .join(".config/pulse/cookie")
                        .into_os_string()
                }),
            )
            .env("CALENDAR_EXECUTABLE", ARCH)
            .env("BATTERY_MENU_EXECUTABLE", ARCH)
            .output()
            .unwrap();
        let log = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            matches!(out.status.code(), Some(0 | 124))
                && log.contains("Configuration Loaded")
                && !log.contains("Failed to load configuration")
                && !log.contains("Cannot open:"),
            "{component}: {log}"
        );
    }
}
#[test]
#[ignore = "GTK 3 and a graphical session"]
fn gtk3() {
    let tmp = tempdir().unwrap();
    let config = tmp.path();
    icons_at(config);
    copy(".config/wlogout", &config.join("wlogout"));
    symlink(format!("{ROOT}/.config/hypr"), config.join("hypr")).unwrap();
    // GTK 3 and GTK 4 cannot coexist in one process.
    let exe = config.join("render");
    run(Command::new("rustc")
        .args(["--edition=2024", "tests/icons/gtk3.rs", "-o"])
        .arg(&exe));
    run(Command::new(exe).current_dir(config));
    assert!(config.join("menu.png").is_file());
}
