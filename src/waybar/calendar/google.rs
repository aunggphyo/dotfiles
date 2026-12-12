//! One per-user service. Only its worker touches the network and Secret Service.
mod api;
mod auth;
mod reminders;
use super::{Result, config, fail, home};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::{
        fs::{DirBuilderExt, PermissionsExt},
        net::{UnixListener, UnixStream},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
type Outcome<T> = std::result::Result<T, &'static str>;
fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn items(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}
pub const HELP: &str = "Usage: arch calendar [COMMAND]
  grid YEAR ZERO_BASED_MONTH    Print the calendar grid
  login | cancel                Start or cancel Google authorization
  logout --confirm              Revoke access and remove local data
  status | sync                 Show status or request synchronization
  list | today | holidays       Print calendars, today's agenda or cached holidays
  settings                      Show preferences and available countries";
fn defaults() -> Value {
    json!({"personal":true,"holidays":false,"reminders":false,"country":"en.mm#holiday@group.v.calendar.google.com","interval":5,"visible":{}})
}
fn private(dir: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(dir)?;
    if dir.is_symlink() {
        return fail("Unsafe calendar directory");
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    Ok(())
}
fn save(path: &Path, value: &Value) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    serde_json::to_writer(&mut tmp, value)?;
    tmp.persist(path)?;
    Ok(())
}
fn load(path: &Path) -> Value {
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null)
}
fn connect(path: &Path) -> Result<UnixStream> {
    if let Ok(stream) = UnixStream::connect(path) {
        return Ok(stream);
    }
    Command::new(env::current_exe()?)
        .args(["calendar", "--service"])
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    for _ in 0..100 {
        thread::sleep(Duration::from_millis(20));
        if let Ok(stream) = UnixStream::connect(path) {
            return Ok(stream);
        }
    }
    fail("Calendar service unavailable")
}
// Report actual dispatch completion to the invoking popup, independently of
// the long-lived sync service. Keep private event links out of the CLI argv.
fn open_event() -> Result<()> {
    use gio::prelude::*;
    use std::os::fd::AsFd;
    let input = gio::UnixInputStream::take_fd(io::stdin().as_fd().try_clone_to_owned()?);
    let input = gio::DataInputStream::new(&input);
    gio::glib::MainContext::default().block_on(async {
        let line = input
            .read_line_utf8_future(gio::glib::Priority::DEFAULT)
            .await?
            .ok_or("Missing event link")?;
        let url: String = serde_json::from_str(&line)?;
        if !api::safe_link(&url) {
            return fail("Invalid calendar event link");
        }
        let handler = gio::AppInfo::default_for_uri_scheme_future("https").await?;
        let mut classes = Vec::new();
        if let Some(id) = handler.id() {
            classes.push(id.trim_end_matches(".desktop").to_lowercase());
        }
        if let Some(class) = handler
            .downcast_ref::<gio::DesktopAppInfo>()
            .and_then(|app| app.startup_wm_class())
        {
            classes.push(class.to_lowercase());
        }
        handler
            .launch_uris_future(&[&url], gio::AppLaunchContext::NONE)
            .await?;
        println!("{}", json!({"dispatched":true, "classes":classes}));
        Ok(())
    })
}

pub fn command(args: &[String]) -> Result<()> {
    if args == ["--open-event"] {
        return open_event();
    }
    let dir = PathBuf::from(env::var_os("XDG_RUNTIME_DIR").ok_or("No desktop session")?)
        .join("arch-calendar");
    private(&dir)?;
    let path = dir.join("service.sock");
    let cmd = match args {
        [a] if a == "--service" => return serve(&path),
        [a, b] if a == "logout" && b == "--confirm" => "logout",
        [a] if a == "logout" => return fail("Confirm removal with arch calendar logout --confirm"),
        [a] if matches!(
            a.as_str(),
            "login"
                | "cancel"
                | "sync"
                | "status"
                | "list"
                | "today"
                | "holidays"
                | "settings"
                | "--watch"
        ) =>
        {
            a
        }
        _ => return fail(HELP),
    };
    let mut stream = connect(&path)?;
    if cmd == "--watch" {
        let mut writer = stream.try_clone()?;
        thread::spawn(move || {
            let _ = io::copy(&mut io::stdin(), &mut writer);
            std::process::exit(0)
        });
        writeln!(stream, "watch")?;
        io::copy(&mut stream, &mut io::stdout())?;
        return Ok(());
    }
    writeln!(stream, "{cmd}")?;
    let mut line = String::new();
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    BufReader::new(stream).read_line(&mut line)?;
    let v: Value = serde_json::from_str(&line)?;
    if let Some(err) = v["error"].as_str() {
        return fail(err);
    }
    let today = chrono::Local::now().format("%F").to_string();
    let data = match cmd {
        "list" => v["calendars"].clone(),
        "today" => v["days"][&today].clone(),
        "holidays" => Value::Array(
            v["days"]
                .as_object()
                .into_iter()
                .flatten()
                .flat_map(|(date, rows)| {
                    items(rows)
                        .filter(|r| r["holiday"] == true)
                        .map(move |r| json!({"date":date,"title":r["title"]}))
                })
                .collect(),
        ),
        "settings" => json!({"preferences":v["prefs"],"countries":v["countries"]}),
        _ => {
            println!("{}", s(&v["status"]));
            return Ok(());
        }
    };
    if cmd == "holidays" && v["prefs"]["holidays"] != true {
        return fail("Enable Public Holidays in Calendar settings");
    }
    if cmd == "holidays" && v["incomplete"] == true {
        return fail("Holiday data unavailable. Check your Google Calendar subscriptions.");
    }
    if cmd != "settings"
        && (v["first"].is_null()
            || cmd == "today"
                && !(s(&v["first"]) <= today.as_str() && today.as_str() < s(&v["last"])))
    {
        return fail(format!("Calendar data unavailable ({})", s(&v["status"])));
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&if data.is_null() { json!([]) } else { data })?
    );
    Ok(())
}
enum Message {
    Request(String, UnixStream),
    Done(&'static str, Outcome<Value>, api::Access),
}
fn serve(path: &Path) -> Result<()> {
    let lock = fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    if lock.try_lock().is_err() {
        return Ok(());
    }
    let _ = fs::remove_file(path);
    let socket = UnixListener::bind(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    let (tx, rx) = mpsc::channel();
    let sender = tx.clone();
    thread::spawn(move || {
        for stream in socket.incoming().flatten() {
            let tx = sender.clone();
            thread::spawn(move || {
                let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                for line in BufReader::new(&stream).lines().map_while(|r| r.ok()) {
                    let Ok(reply) = stream.try_clone() else { break };
                    if tx.send(Message::Request(line, reply)).is_err() {
                        break;
                    }
                }
            });
        }
    });
    let base = config()?.join("arch/calendar");
    let cache_dir = env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or(home()?.join(".cache"))
        .join("arch/calendar");
    private(&base)?;
    private(&cache_dir)?;
    let settings = base.join("preferences.json");
    let marker = base.join("connected");
    let file = cache_dir.join("events.json");
    let sent = cache_dir.join("notified.json");
    let mut prefs = load(&settings);
    if !prefs.is_object() {
        prefs = defaults()
    }
    let mut connected = marker.exists();
    let mut cache = if connected { load(&file) } else { Value::Null };
    let mut view = api::view(&cache, &prefs);
    let mut alarms = reminders::Reminders::new(&sent);
    let mut configured = auth::client().is_some();
    let mut status = if !configured {
        "Not configured"
    } else if connected {
        "Syncing…"
    } else {
        "Not connected"
    };
    let mut watchers: Vec<(UnixStream, Option<u64>)> = vec![];
    let mut next = Instant::now();
    let mut failures = 0u32;
    let mut access = api::Access::default();
    let mut job = None;
    let mut cancel = Arc::new(AtomicBool::new(false));
    let mut logout = false;
    let mut pending = false;
    let mut check_client = Instant::now();
    let mut revision = 0u64;
    loop {
        let mut reply = None;
        let mut action = None;
        let mut changed = false;
        let mut error = None;
        match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(Message::Request(line, stream)) => {
                let req: Value = serde_json::from_str(&line).unwrap_or_else(|_| json!({"op":line}));
                let op = s(&req["op"]);
                configured = auth::client().is_some();
                if status == "Not configured" && configured {
                    status = if connected {
                        "Syncing…"
                    } else {
                        "Not connected"
                    };
                    changed = true;
                }
                if !configured && job.is_none() && status != "Not configured" {
                    status = "Not configured";
                    changed = true;
                }
                if op == "watch" {
                    watchers.push((stream, None));
                    changed = true
                } else if !req["op"].is_null() && !line.starts_with('{') {
                    reply = Some(stream)
                }
                match op {
                    "login"
                        if job.is_none()
                            && (!connected
                                || status == "Reconnect"
                                || status == "Permission denied") =>
                    {
                        if auth::client().is_some() {
                            action = Some("login")
                        } else {
                            error = Some("Google Calendar is not configured")
                        }
                    }
                    "login" => error = Some("Already connected or busy"),
                    "cancel" if job == Some("login") => {
                        cancel.store(true, Ordering::Release);
                        status = "Cancelled";
                        changed = true
                    }
                    "logout" if connected && !logout => {
                        // Stop displaying private data immediately, even if the keyring is locked.
                        cache = Value::Null;
                        alarms.clear();
                        for path in [&file, &settings, &sent] {
                            if path.exists() {
                                fs::remove_file(path)?
                            }
                        }
                        prefs = defaults();
                        view = api::view(&cache, &prefs);
                        revision = revision.wrapping_add(1);
                        logout = true;
                        cancel.store(true, Ordering::Release);
                        status = "Disconnecting…";
                        changed = true
                    }
                    "sync"
                        if connected
                            && job.is_none()
                            && (status != "Rate limited" || Instant::now() >= next) =>
                    {
                        action = Some("sync")
                    }
                    "sync" if !connected => error = Some("Connect Google Calendar first"),
                    "set" if connected && !logout => {
                        let k = s(&req["key"]);
                        let v = &req["value"];
                        let id = s(&req["id"]);
                        let mut update = prefs.clone();
                        match k {
                            "personal" | "holidays" | "reminders" if v.is_boolean() => {
                                update[k] = v.clone()
                            }
                            "country" if view["countries"].get(s(v)).is_some() => {
                                update[k] = v.clone()
                            }
                            "interval" if matches!(v.as_u64(), Some(5 | 10 | 15 | 30 | 60)) => {
                                update[k] = v.clone()
                            }
                            "visible"
                                if v.is_boolean()
                                    && items(&view["calendars"]).any(|c| c["id"] == id) =>
                            {
                                update[k][id] = v.clone()
                            }
                            _ => continue,
                        }
                        if save(&settings, &update).is_ok() {
                            prefs = update;
                            view = api::view(&cache, &prefs);
                            revision = revision.wrapping_add(1);
                            if matches!(k, "holidays" | "country") {
                                pending = true
                            }
                            if k == "interval" {
                                next = Instant::now() + interval(&prefs)
                            }
                        } else {
                            status = "Storage unavailable"
                        }
                        changed = true
                    }
                    "open" => {
                        let url = s(&req["url"]).to_owned();
                        if api::safe_link(&url) {
                            thread::spawn(move || {
                                let _ = auth::open(&url);
                            });
                        }
                    }
                    _ => {}
                }
            }
            Ok(Message::Done(kind, result, credentials)) => {
                access = credentials;
                job = None;
                changed = true;
                if logout && kind != "logout" {
                    continue;
                }
                match result {
                    Ok(_) if kind == "login" => {
                        connected = true;
                        cache = Value::Null;
                        alarms.clear();
                        let _ = fs::remove_file(&file);
                        save(&marker, &json!(true))?;
                        action = Some("sync")
                    }
                    Ok(_) if kind == "logout" => {
                        connected = false;
                        logout = false;
                        pending = false;
                        cache = Value::Null;
                        alarms.clear();
                        for path in [&file, &marker, &settings, &sent] {
                            if path.exists() {
                                fs::remove_file(path)?
                            }
                        }
                        prefs = defaults();
                        status = "Not connected";
                    }
                    Ok(data) => {
                        status = if save(&file, &data).is_ok() {
                            "Synced"
                        } else {
                            "Storage unavailable"
                        };
                        cache = data;
                        failures = 0;
                        next = Instant::now() + interval(&prefs);
                    }
                    Err(reason) => {
                        status = if kind == "logout" {
                            "Unlock keyring to disconnect"
                        } else if kind == "login" && connected {
                            "Reconnect"
                        } else {
                            reason
                        };
                        logout = false;
                        failures = (failures + 1).min(8);
                        next = Instant::now() + Duration::from_secs((15u64 << failures).min(3600));
                    }
                }
                view = api::view(&cache, &prefs);
                revision = revision.wrapping_add(1);
            }
            Err(_) => {}
        }
        if job.is_none() && check_client.elapsed() >= Duration::from_secs(15) {
            check_client = Instant::now();
            let present = auth::client().is_some();
            if present != configured {
                configured = present;
                status = if !present {
                    "Not configured"
                } else if connected {
                    next = Instant::now();
                    "Syncing…"
                } else {
                    "Not connected"
                };
                changed = true;
            }
        }
        if job.is_none() {
            if logout {
                action = Some("logout")
            } else if connected
                && action.is_none()
                && !matches!(
                    status,
                    "Reconnect"
                        | "Permission denied"
                        | "Not configured"
                        | "Unlock keyring to disconnect"
                )
                && (Instant::now() >= next || pending && status != "Rate limited")
            {
                action = Some("sync")
            }
        }
        if let Some(kind) = action {
            let client = auth::client();
            changed = true;
            if client.is_none() && kind != "logout" {
                status = "Not configured";
                error = Some("Google Calendar is not configured")
            } else {
                job = Some(kind);
                cancel = Arc::new(AtomicBool::new(false));
                if kind == "sync" {
                    pending = false
                }
                status = match kind {
                    "login" => "Connecting to Google",
                    "logout" => "Disconnecting…",
                    _ => "Syncing…",
                };
                let mut credentials = if kind == "sync" {
                    std::mem::take(&mut access)
                } else {
                    api::Access::default()
                };
                let (tx, cancel, cache, prefs) =
                    (tx.clone(), cancel.clone(), cache.clone(), prefs.clone());
                thread::spawn(move || {
                    let result = match kind {
                        "login" => auth::login(&client.unwrap(), &cancel).and_then(|token| {
                            let token = zeroize::Zeroizing::new(token);
                            if cancel.load(Ordering::Acquire) {
                                return Err("Cancelled");
                            }
                            auth::keyring("store", Some(&token)).map(|_| Value::Null)
                        }),
                        "logout" => auth::logout().map(|_| Value::Null),
                        _ => api::sync(&mut credentials, &client.unwrap(), cache, &prefs, &cancel),
                    };
                    let _ = tx.send(Message::Done(kind, result, credentials));
                });
            }
        }
        if connected && !logout {
            alarms.tick(&view["alarms"])
        }
        if changed || reply.is_some() {
            view["status"] = json!(if status == "Synced" && view["incomplete"] == true {
                "Sync failed"
            } else {
                status
            });
            view["connected"] = json!(connected);
            view["configured"] = json!(configured);
            // Status changes must not rebuild the agenda, reset scroll or resend private rows.
            let mut public = None;
            let snapshot = || {
                let mut data = view.clone();
                data.as_object_mut().unwrap().remove("alarms");
                data
            };
            if changed {
                let patch = json!({"partial":true,"status":view["status"],"connected":connected,"configured":configured});
                watchers.retain_mut(|(w, seen)| {
                    let data = if *seen == Some(revision) {
                        &patch
                    } else {
                        *seen = Some(revision);
                        public.get_or_insert_with(snapshot)
                    };
                    writeln!(w, "{data}").is_ok()
                })
            }
            if let Some(mut w) = reply {
                let mut public = public.unwrap_or_else(snapshot);
                public["error"] = json!(error);
                let _ = writeln!(w, "{public}");
            }
        }
    }
}
fn interval(p: &Value) -> Duration {
    Duration::from_secs(60 * p["interval"].as_u64().unwrap_or(5).clamp(5, 60))
}
