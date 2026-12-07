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
            return Err(format!(
                "{program} timed out; check daemon/background mode and network"
            ));
        }
        return Err(format!(
            "{program}: {}",
            err.filter(|s| !s.trim().is_empty())
                .or(out)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(
                    || "command failed; check daemon, authentication and network".into()
                )
        ));
    }
    Ok(out.map(|s| s.trim().to_owned()).unwrap_or_default())
}
pub async fn cli(args: &[&str]) -> Reply<String> {
    let mut full = vec!["-t", "20"];
    full.extend_from_slice(args);
    command("expressvpnctl", &full, 25).await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Connection {
    Connected,
    Disconnected,
    Connecting,
    Disconnecting,
    Reconnecting,
    Interrupted,
    Unknown,
}
impl Connection {
    pub fn parse(s: &str) -> Self {
        match s.trim() {
            "Connected" => Self::Connected,
            "Disconnected" => Self::Disconnected,
            "Connecting" => Self::Connecting,
            "Disconnecting" => Self::Disconnecting,
            "Reconnecting" | "DisconnectingToReconnect" => Self::Reconnecting,
            "Interrupted" => Self::Interrupted,
            _ => Self::Unknown,
        }
    }
    pub fn stable(self) -> bool {
        matches!(self, Self::Connected | Self::Disconnected)
    }
    pub fn operable(self) -> bool {
        self.stable() || self == Self::Interrupted
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Connected => "Protected",
            Self::Disconnected => "Disconnected",
            Self::Connecting => "Connecting",
            Self::Disconnecting => "Disconnecting",
            Self::Reconnecting => "Reconnecting",
            Self::Interrupted => "Interrupted",
            Self::Unknown => "Unknown",
        }
    }
    pub fn class(self) -> &'static str {
        match self {
            Self::Connected => "connected",
            Self::Disconnected | Self::Interrupted => "disconnected",
            Self::Unknown => "unknown",
            _ => "connecting",
        }
    }
}

pub fn regions(text: &str) -> Reply<Vec<String>> {
    let mut result = Vec::new();
    for line in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        // Verified v5 output is one opaque identifier per line. Fail closed on
        // diagnostics/format changes rather than offering them as VPN locations.
        if line.len() > 160
            || !line
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-().".contains(c))
        {
            return Err("Unrecognized ExpressVPN regions output".into());
        }
        if !result.iter().any(|r| r == line) {
            result.push(line.to_owned());
        }
    }
    if result.is_empty() {
        return Err("ExpressVPN returned no regions".into());
    }
    Ok(result)
}
pub fn location(id: &str) -> String {
    if id == "smart" {
        return "Smart Location".into();
    }
    id.split('-')
        .map(|word| {
            let mut chars = word.chars();
            chars
                .next()
                .map(|c| c.to_uppercase().to_string() + chars.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn states() {
        for s in [
            "Connecting",
            "Disconnecting",
            "Reconnecting",
            "Interrupted",
            "DisconnectingToReconnect",
        ] {
            assert!(!Connection::parse(s).stable());
        }
        assert_eq!(Connection::parse("Connected\n"), Connection::Connected);
        assert_eq!(Connection::parse("not Connected"), Connection::Unknown);
    }
    #[test]
    fn exact_identifiers() {
        assert_eq!(
            regions("smart\nindia-(via-uk)\nusa-st.-louis\nsmart\n").unwrap(),
            ["smart", "india-(via-uk)", "usa-st.-louis"]
        );
        assert!(regions("Error: daemon unavailable").is_err());
        assert!(regions("").is_err());
    }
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
