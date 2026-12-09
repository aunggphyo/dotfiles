use gtk4::gio;
use std::ffi::OsStr;

pub type Reply<T> = Result<T, String>;

// GIO runs and drains both pipes asynchronously on GLib's main context.
// GNU timeout also bounds a CLI that stops responding to its own -t option.
struct Running(gio::Subprocess, bool);
impl Drop for Running {
    fn drop(&mut self) {
        // timeout forwards TERM to its child process group, including on task
        // cancellation, and enforces the two-second kill grace period.
        if !self.1 {
            self.0.send_signal(15);
        }
    }
}
pub async fn command(program: &str, args: &[&str], seconds: u32) -> Reply<String> {
    let duration = seconds.to_string();
    let argv: Vec<&OsStr> = ["timeout", "--kill-after=2", &duration, program]
        .into_iter()
        .chain(args.iter().copied())
        .map(OsStr::new)
        .collect();
    let process = gio::Subprocess::newv(
        &argv,
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE,
    )
    .map_err(|e| format!("Cannot start {program}: {e}"))?;
    let mut running = Running(process.clone(), false);
    let (out, err) = process
        .communicate_utf8_future(None)
        .await
        .map_err(|e| e.to_string())?;
    running.1 = true;
    if !process.is_successful() {
        if process.has_exited() && matches!(process.exit_status(), 124 | 137) {
            return Err(format!("{program} timed out"));
        }
        return Err(format!(
            "{program}: {}",
            err.filter(|s| !s.trim().is_empty())
                .or(out)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "command failed".into())
        ));
    }
    Ok(out.map(|s| s.trim().to_owned()).unwrap_or_default())
}
#[cfg(test)]
mod process_tests {
    use super::*;
    use gtk4::glib;
    use std::os::unix::fs::PermissionsExt;
    fn script(body: &str) -> tempfile::NamedTempFile {
        use std::io::Write;
        let mut script = tempfile::NamedTempFile::new().unwrap();
        writeln!(script, "#!/bin/sh\n{body}").unwrap();
        script
            .as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o700))
            .unwrap();
        script
    }
    #[test]
    fn asynchronous_arguments_errors_and_timeouts() {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                context.block_on(async {
                    let executable = script("printf '%s\\n' \"$#\" \"$1\" \"$2\"");
                    // Drop the writable descriptor before exec (Linux ETXTBSY).
                    let path = executable.into_temp_path();
                    let output = command(path.to_str().unwrap(), &["connect", "india-(via-uk)"], 2)
                        .await
                        .unwrap();
                    assert_eq!(output, "2\nconnect\nindia-(via-uk)");
                    let failed = script_for_error();
                    let error = command(failed.to_str().unwrap(), &[], 2).await.unwrap_err();
                    assert!(error.contains("authentication required"));
                    let sleeper = script("sleep 5").into_temp_path();
                    let start = std::time::Instant::now();
                    assert!(
                        command(sleeper.to_str().unwrap(), &[], 1)
                            .await
                            .unwrap_err()
                            .contains("timed out")
                    );
                    assert!(start.elapsed() < std::time::Duration::from_secs(4));
                    assert!(
                        command("/definitely/missing/vpn-command", &[], 1)
                            .await
                            .is_err()
                    );
                })
            })
            .unwrap();
    }
    fn script_for_error() -> tempfile::TempPath {
        script("echo 'authentication required' >&2; exit 1").into_temp_path()
    }
}
