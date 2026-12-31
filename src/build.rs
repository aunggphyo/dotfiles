use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/common/font_weight.rs");
    println!("cargo:rerun-if-changed=src/waybar/native/gtk3.rs");
    println!("cargo:rerun-if-changed=src/waybar/native/tray.rs");
    println!("cargo:rerun-if-changed=src/waybar/native/tray_icons.rs");
    println!("cargo:rerun-if-changed=src/waybar/native/running_apps.rs");
    println!("cargo:rerun-if-changed=src/desktop/window_order.rs");
    println!("cargo:rerun-if-changed=src/install/chooser_dialog.rs");
    build_module("src/install/chooser.rs", "chooser", "chooser.so");
    build_module(
        "src/waybar/native/waybar_tooltips.rs",
        "waybar_tooltips",
        "waybar-tooltips.so",
    );
}

fn build_module(source: &str, name: &str, output: &str) {
    println!("cargo:rerun-if-changed={source}");
    let status = Command::new(env::var_os("RUSTC").expect("Cargo supplies rustc"))
        .args([
            "--edition=2024",
            "--crate-type=cdylib",
            "--crate-name",
            name,
            "-C",
            "opt-level=2",
            "--target",
        ])
        .arg(env::var_os("TARGET").expect("Cargo supplies target"))
        .args([source, "-o"])
        .arg(PathBuf::from(env::var_os("OUT_DIR").unwrap()).join(output))
        .status()
        .expect("Rust compiler is required");
    assert!(status.success(), "GTK module {name} failed to compile");
}
