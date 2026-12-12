use std::{env, path::PathBuf, process::Command};
fn main() {
    println!("cargo:rerun-if-changed=src/install/chooser.c");
    let flags = Command::new("pkg-config")
        .args(["--cflags", "--libs", "gtk+-3.0"])
        .output()
        .expect("pkg-config is required");
    assert!(
        flags.status.success(),
        "GTK 3 development files are required"
    );
    let status = Command::new("cc")
        .args(["-shared", "-fPIC", "-O2", "src/install/chooser.c", "-o"])
        .arg(PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("chooser.so"))
        .args(String::from_utf8_lossy(&flags.stdout).split_whitespace())
        .status()
        .expect("C compiler is required");
    assert!(status.success(), "GTK chooser module compilation failed");

    println!("cargo:rerun-if-changed=src/waybar/native/waybar_tooltips.rs");
    println!("cargo:rerun-if-changed=src/waybar/native/gtk3.rs");
    let status = Command::new(env::var_os("RUSTC").expect("Cargo supplies rustc"))
        .args([
            "--edition=2024",
            "--crate-type=cdylib",
            "--crate-name=waybar_tooltips",
            "-C",
            "opt-level=2",
            "--target",
        ])
        .arg(env::var_os("TARGET").expect("Cargo supplies target"))
        .args(["src/waybar/native/waybar_tooltips.rs", "-o"])
        .arg(PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("waybar-tooltips.so"))
        .status()
        .expect("Rust compiler is required");
    assert!(status.success(), "Waybar tooltip module compilation failed");
}
