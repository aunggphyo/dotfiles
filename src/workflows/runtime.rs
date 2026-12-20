//! Shared process, path, IPC and menu primitives. No shell interpreter is used.
use crate::common::{Result, fail, home, write_atomic};
use serde_json::Value;
use std::{
    env, fs,
    io::{Read, Write},
    os::unix::{fs::MetadataExt, net::UnixStream, process::ExitStatusExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};

pub fn config() -> Result<PathBuf> {
    Ok(env_path("XDG_CONFIG_HOME").unwrap_or(home()?.join(".config")))
}
pub fn cache() -> Result<PathBuf> {
    Ok(env_path("XDG_CACHE_HOME").unwrap_or(home()?.join(".cache")))
}
pub fn state() -> Result<PathBuf> {
    Ok(env_path("XDG_STATE_HOME").unwrap_or(home()?.join(".local/state"))).map(|p| p.join("arch"))
}
pub fn env_path(key: &str) -> Option<PathBuf> {
    env::var_os(key)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}
pub fn runtime() -> Result<PathBuf> {
    if let Some(path) = env_path("XDG_RUNTIME_DIR") {
        Ok(path)
    } else {
        let path = state()?.join("runtime");
        Ok(path)
    }
}
pub fn text(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path).unwrap_or_default()
}
pub fn save(path: impl AsRef<Path>, text: impl AsRef<[u8]>) -> Result<()> {
    write_atomic(path.as_ref(), text.as_ref())
}
pub fn strv<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}
pub fn array(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}
pub fn output(tool: &str, args: &[&str]) -> Result<String> {
    let out = Command::new(tool)
        .args(args)
        .output()
        .map_err(|e| format!("Cannot run {tool}: {e}"))?;
    if !out.status.success() {
        return fail(format!(
            "{tool} failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8(out.stdout)?.trim_end().to_owned())
}
pub fn run(tool: &str, args: &[&str]) -> Result<()> {
    output(tool, args).map(|_| ())
}
pub fn status(tool: &str, args: &[&str]) -> bool {
    Command::new(tool)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
pub fn spawn(tool: &str, args: &[&str]) -> Result<Child> {
    Ok(Command::new(tool)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?)
}
pub fn launch(tool: &str, args: &[&str]) -> Result<()> {
    let mut child = spawn(tool, args)?;
    std::thread::sleep(Duration::from_millis(100));
    if let Some(exit) = child.try_wait()?
        && !exit.success()
    {
        return fail(format!("{tool} exited with {exit}"));
    }
    Ok(())
}
pub fn own(args: &[&str]) -> Result<()> {
    crate::dispatch(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
}
pub fn background(args: &[&str]) -> Result<Child> {
    spawn(
        env::current_exe()?
            .to_str()
            .ok_or("Invalid executable path")?,
        args,
    )
}
pub fn notify(title: &str, body: &str) {
    notify_category(title, body, "");
}
pub fn notify_category(title: &str, body: &str, category: &str) {
    use gio::glib::variant::ToVariant;
    if crate::notify::client::notify(
        title,
        body,
        "",
        std::collections::HashMap::from([("category", category.to_variant())]),
    ) {
        return;
    }
    let _ = run(
        "notify-send",
        &["-u", "low", "-a", "Arch", "-c", category, "--", title, body],
    );
}
pub fn notify_transient(title: &str, body: &str) {
    use gio::glib::variant::ToVariant;
    if crate::notify::client::notify(
        title,
        body,
        "",
        std::collections::HashMap::from([
            ("transient", true.to_variant()),
            ("nox-bypass-dnd", true.to_variant()),
            (
                "x-canonical-private-synchronous",
                "arch-power-mode".to_variant(),
            ),
        ]),
    ) {
        return;
    }
    let _ = run(
        "notify-send",
        &[
            "--transient",
            "-u",
            "low",
            "-a",
            "Arch",
            "-h",
            "boolean:nox-bypass-dnd:true",
            "-h",
            "string:x-canonical-private-synchronous:arch-power-mode",
            "--",
            title,
            body,
        ],
    );
}
pub fn exists(tool: &str) -> bool {
    crate::install::which(tool)
}
pub fn sleep(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}
pub fn lock(name: &str) -> Result<fs::File> {
    fs::create_dir_all(runtime()?)?;
    let file = fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(runtime()?.join(format!("arch-{name}.lock")))?;
    file.lock()?;
    Ok(file)
}
pub fn lua(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => out.push_str(&format!("\\{:03}", c as u32)),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}
pub fn eval(code: &str) -> Result<()> {
    hypr_command(&["eval", code])
}
pub fn hypr_command(args: &[&str]) -> Result<()> {
    let out = match socket(false) {
        Ok(path) => socket_reply(&path, &format!("/{}", args.join(" ")))?,
        Err(_) => output("hyprctl", args)?,
    };
    if !out.is_empty() && out.trim() != "ok" {
        return fail(format!("Hyprland rejected the operation: {out}"));
    }
    Ok(())
}
pub fn hypr(args: &[&str]) -> Result<Value> {
    if let Ok(path) = socket(false) {
        return Ok(serde_json::from_str(&socket_reply(
            &path,
            &format!("j/{}", args.join(" ")),
        )?)?);
    }
    Ok(serde_json::from_str(&output(
        "hyprctl",
        &[["-j"].as_slice(), args].concat(),
    )?)?)
}

/// Get placement inputs in one compositor dispatch, without stale geometry caches.
pub fn popup_geometry() -> Result<[Value; 3]> {
    let reply = match socket(false) {
        Ok(path) => socket_reply(&path, "[[BATCH]]j/monitors;j/cursorpos;j/layers")?,
        Err(_) => output("hyprctl", &["--batch", "-j", "monitors;cursorpos;layers"])?,
    };
    // Hyprland returns consecutive JSON values separated by whitespace.
    let values = serde_json::Deserializer::from_str(&reply)
        .into_iter::<Value>()
        .collect::<std::result::Result<Vec<_>, _>>()?;
    values
        .try_into()
        .map_err(|_| "Invalid popup geometry response".into())
}

/// Dispatch to an initialized popup without starting a second Qt process.
pub fn popup_command(name: &str, args: serde_json::Value) -> Result<Option<bool>> {
    match send_popup(name, args)? {
        Some(socket) => popup_reply(socket),
        None => Ok(None),
    }
}

/// Serialize writes in input order, independently of the host's reply time.
pub(crate) fn send_popup(name: &str, args: Value) -> Result<Option<UnixStream>> {
    let Ok(display) = env::var("WAYLAND_DISPLAY") else {
        return Ok(None);
    };
    if display.is_empty()
        || !display
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
    {
        return Ok(None);
    }
    let path = runtime()?.join(format!("arch-popup-{display}-{name}"));
    let Ok(mut socket) = std::os::unix::net::UnixStream::connect(path) else {
        return Ok(None);
    };
    socket.set_read_timeout(Some(Duration::from_millis(300)))?;
    socket.set_write_timeout(Some(Duration::from_millis(300)))?;
    let request = serde_json::json!({"configHome": config()?, "args": args});
    let mut bytes = serde_json::to_vec(&request)?;
    bytes.push(b'\n');
    // Once delivered, a failed acknowledgement must not replay the toggle.
    crate::notify::trace::mark("popup-request-dispatched", 0);
    socket.write_all(&bytes)?;
    Ok(Some(socket))
}

pub(crate) fn popup_reply(socket: UnixStream) -> Result<Option<bool>> {
    use std::io::{BufRead, BufReader};
    let mut reply = String::new();
    BufReader::new(socket).read_line(&mut reply)?;
    match reply.trim() {
        "opened" => Ok(Some(true)),
        "closed" => Ok(Some(false)),
        "unavailable" => Ok(None),
        _ => fail("Popup did not acknowledge the request"),
    }
}

/// Another launcher holds the startup lock. Watch before retrying so socket
/// creation cannot be missed. A bind can briefly precede listen, so allow a
/// short retry on that event rather than repeatedly spawning the IPC client.
pub(crate) fn wait_for_popup(name: &str, args: Value, timeout: Duration) -> Result<bool> {
    let Ok(display) = env::var("WAYLAND_DISPLAY") else {
        return Ok(false);
    };
    let dir = runtime()?;
    let path = dir.join(format!("arch-popup-{display}-{name}"));
    let mut watch = super::file_watch::DirectoryWatch::new()?;
    watch.add(&dir, false)?;
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if popup_command(name, args.clone())?.is_some() {
            return Ok(true);
        }
        if path.exists() {
            // Only retry the bind/listen race once per socket creation.
            watch.wait(Some(Duration::from_millis(1)))?;
            if popup_command(name, args.clone())?.is_some() {
                return Ok(true);
            }
        }
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() || !watch.wait(Some(left))? {
                // One final attempt covers an event racing listen().
                return Ok(popup_command(name, args)?.is_some());
            }
            let mut relevant = false;
            watch.drain(|event, _| relevant |= event == path || event.as_os_str().is_empty())?;
            if relevant {
                break;
            }
        }
    }
}

pub fn socket(event: bool) -> Result<PathBuf> {
    let root = runtime()?.join("hypr");
    let filename = if event {
        ".socket2.sock"
    } else {
        ".socket.sock"
    };
    if let Ok(sig) = env::var("HYPRLAND_INSTANCE_SIGNATURE") {
        let path = root.join(sig).join(filename);
        if path.exists() {
            return Ok(path);
        }
        return fail("No socket for the selected Hyprland instance");
    }
    if let Ok(entries) = fs::read_dir(root) {
        for e in entries {
            let path = e?.path().join(filename);
            if path.exists() {
                return Ok(path);
            }
        }
    }
    fail("No live Hyprland IPC socket")
}
pub fn request(command: &str) -> Result<Value> {
    Ok(serde_json::from_str(&socket_reply(
        &socket(false)?,
        command,
    )?)?)
}
pub(crate) fn socket_reply(path: &Path, command: &str) -> Result<String> {
    let mut stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    stream.write_all(command.as_bytes())?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply)?;
    Ok(reply)
}
static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static EVENT_WAKE: std::sync::OnceLock<UnixStream> = std::sync::OnceLock::new();
extern "C" fn stop(_signal: i32) {
    RUNNING.store(false, std::sync::atomic::Ordering::Relaxed);
    if let Some(wake) = EVENT_WAKE.get() {
        // A nonblocking write wakes poll even when another thread caught the signal.
        let _ = rustix::io::write(wake, &[1]);
    }
}
pub fn handle_signals() {
    unsafe extern "C" {
        fn signal(signal: i32, handler: usize) -> usize;
    }
    // SAFETY: Linux/POSIX signal(), using a process-lifetime C ABI handler that
    // uses only a lock-free flag and async-signal-safe write on a preopened fd.
    unsafe {
        signal(2, stop as *const () as usize);
        signal(15, stop as *const () as usize);
    }
}
pub fn running() -> bool {
    RUNNING.load(std::sync::atomic::Ordering::Relaxed)
}
pub struct ChildGuard(pub Option<Child>);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(child) = self.0.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Read compositor events without idle wakeups. Keep incomplete records until
/// the next read and reconnect if the compositor replaces its socket.
pub fn events(mut event: impl FnMut(&str) -> Result<()>) -> Result<()> {
    use rustix::event::{PollFd, PollFlags, poll};
    let (wake, sender) = UnixStream::pair()?;
    sender.set_nonblocking(true)?;
    EVENT_WAKE
        .set(sender)
        .map_err(|_| "Duplicate compositor event listener")?;
    handle_signals();
    while running() {
        let mut stream = match socket(true).and_then(|path| Ok(UnixStream::connect(path)?)) {
            Ok(stream) => stream,
            Err(error) => {
                eprintln!("arch: Hyprland event socket: {error}");
                sleep(500);
                continue;
            }
        };
        let mut buffered = Vec::new();
        let mut chunk = [0_u8; 4096];
        while running() {
            let mut fds = [
                PollFd::new(&stream, PollFlags::IN),
                PollFd::new(&wake, PollFlags::IN),
            ];
            match poll(&mut fds, None) {
                Err(rustix::io::Errno::INTR) => continue,
                result => {
                    result?;
                }
            }
            if !running() {
                return Ok(());
            }
            let n = match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    eprintln!("arch: event connection closed: {e}");
                    break;
                }
            };
            buffered.extend_from_slice(&chunk[..n]);
            while let Some(index) = buffered.iter().position(|b| *b == b'\n') {
                event(String::from_utf8_lossy(&buffered[..index]).trim_end_matches('\r'))?;
                buffered.drain(..=index);
            }
            if buffered.len() > 1024 * 1024 {
                return fail("Hyprland event exceeds 1 MiB");
            }
        }
        if !buffered.is_empty() {
            event(&String::from_utf8_lossy(&buffered))?;
        }
        if running() {
            sleep(500);
        }
    }
    Ok(())
}
pub fn menu(title: &str, rows: &[String], theme: &str) -> Result<Option<usize>> {
    let theme_path = config()?.join("hypr/rofi").join(theme);
    let toggle = theme == "config-wallpaper.rasi";
    // Hold only the check/spawn interval: the next keypress must be able to
    // close the running menu rather than waiting for its selection to finish.
    let startup_lock = if toggle {
        let guard = lock(&format!("popup-{theme}"))?;
        if close_rofi_menu(&theme_path, title)? {
            return Ok(None);
        }
        Some(guard)
    } else {
        None
    };
    let mut command = Command::new("rofi");
    // The input is a complete in-memory snapshot. Let Rofi measure the native
    // list once before mapping instead of painting a partially arrived pipe.
    command.args([
        "-i",
        "-dmenu",
        "-sync",
        "-no-custom",
        "-format",
        "i",
        "-p",
        title,
    ]);
    if theme_path.is_file() {
        command.arg("-config").arg(theme_path);
    }
    if toggle {
        command.arg("-theme-str").arg(crate::desktop::rofi_theme(
            &config()?.join("waybar/style.css"),
        )?);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    drop(startup_lock);
    let mut input = child.stdin.take().ok_or("No Rofi stdin")?;
    let row_data = rows.join("\n") + "\n";
    let writer = std::thread::spawn(move || input.write_all(row_data.as_bytes()));
    let out = child.wait_with_output()?;
    let written = writer.join().map_err(|_| "Menu input writer failed")?;
    if out.status.success() {
        written?;
    }
    if out.status.code() == Some(1) || (toggle && out.status.signal() == Some(15)) {
        return Ok(None);
    }
    if !out.status.success() {
        return fail(format!("Rofi failed: {}", out.status));
    }
    let index = String::from_utf8(out.stdout)?.trim().parse::<usize>()?;
    if index >= rows.len() {
        return fail("Invalid menu selection");
    }
    Ok(Some(index))
}

fn close_rofi_menu(theme: &Path, title: &str) -> Result<bool> {
    use std::os::unix::ffi::OsStrExt;
    let uid = fs::metadata("/proc/self")?.uid();
    for entry in fs::read_dir("/proc")? {
        let Ok(entry) = entry else { continue };
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        let path = entry.path();
        if !fs::metadata(&path).is_ok_and(|m| m.uid() == uid)
            || !fs::read_link(path.join("exe"))
                .is_ok_and(|p| p.file_name().is_some_and(|n| n == "rofi"))
        {
            continue;
        }
        let args = fs::read(path.join("cmdline")).unwrap_or_default();
        let args = args.split(|b| *b == 0).collect::<Vec<_>>();
        let same_config = args
            .windows(2)
            .any(|a| a[0] == b"-config" && a[1] == theme.as_os_str().as_bytes());
        let same_title = args
            .windows(2)
            .any(|a| a[0] == b"-p" && a[1] == title.as_bytes());
        if same_config && same_title && status("kill", &["-TERM", &pid.to_string()]) {
            return Ok(true);
        }
    }
    Ok(false)
}
pub fn input(title: &str, initial: &str) -> Result<Option<String>> {
    let out = Command::new("rofi")
        .args(["-dmenu", "-p", title, "-filter", initial])
        .stdin(Stdio::null())
        .output()?;
    if !out.status.success() {
        return Ok(None);
    }
    let value = String::from_utf8(out.stdout)?.trim().to_owned();
    Ok((!value.is_empty()).then_some(value))
}
pub fn action<'a>(args: &'a [String], default: &'a str, allowed: &[&str]) -> Result<&'a str> {
    let result = match args {
        [] => default,
        [arg] => arg.strip_prefix("--").unwrap_or(arg),
        _ => return fail("Only one action is allowed"),
    };
    if !allowed.contains(&result) {
        return fail(format!(
            "Invalid action {result:?}; choose {}",
            allowed.join(", ")
        ));
    }
    Ok(result)
}
// Parse configured application command words, without eval, substitutions or a shell.
pub fn words(value: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut escape = false;
    let mut started = false;
    for c in value.chars() {
        if escape {
            word.push(c);
            escape = false;
            started = true;
            continue;
        }
        if c == '\\' && quote != Some('\'') {
            escape = true;
            started = true;
            continue;
        }
        if matches!(c, '\'' | '"') {
            if quote == Some(c) {
                quote = None
            } else if quote.is_none() {
                quote = Some(c)
            } else {
                word.push(c)
            }
            started = true;
            continue;
        }
        if c.is_whitespace() && quote.is_none() {
            if started {
                out.push(std::mem::take(&mut word));
                started = false
            }
        } else {
            word.push(c);
            started = true
        }
    }
    if quote.is_some() || escape {
        return fail("Unclosed quote or escape in application command");
    }
    if started {
        out.push(word)
    }
    Ok(out)
}

pub fn pipe(tool: &str, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
    let mut child = Command::new(tool)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdin = child.stdin.take().ok_or("No child input pipe")?;
    let bytes = input.to_vec();
    let writer = std::thread::spawn(move || stdin.write_all(&bytes));
    let out = child.wait_with_output()?;
    let write = writer.join().map_err(|_| "Input writer failed")?;
    if !out.status.success() {
        return fail(format!(
            "{tool} failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    write?;
    Ok(out.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn configured_words_are_data() {
        assert_eq!(
            words("ghostty --title 'a b; $HOME'").unwrap(),
            ["ghostty", "--title", "a b; $HOME"]
        );
        assert!(words("'unfinished").is_err());
        assert_eq!(lua("a\"]]\\\n"), "\"a\\\"]]\\\\\\n\"");
    }
}
