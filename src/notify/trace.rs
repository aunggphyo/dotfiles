//! Opt-in, cross-process CLOCK_MONOTONIC tracing; disabled during normal use.
use std::{fs::OpenOptions, io::Write, path::PathBuf, sync::OnceLock};

pub fn enabled() -> bool {
    path().is_some()
}
fn path() -> Option<&'static PathBuf> {
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| std::env::var_os("ARCH_NOTIFY_TRACE_FILE").map(PathBuf::from))
        .as_ref()
}
pub fn mark(stage: &str, id: u32) {
    if let Some(path) = path() {
        let line = serde_json::json!({"stage":stage,"id":id,"mono_us":gio::glib::monotonic_time(),"pid":std::process::id()});
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = file.write_all(format!("{line}\n").as_bytes());
        }
    }
}
