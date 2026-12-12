use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use soup::prelude::*;
use std::net::TcpListener;
use zeroize::Zeroizing;

pub const SCOPE: &str = "https://www.googleapis.com/auth/calendar.readonly";
const TOKEN: &str = "https://oauth2.googleapis.com/token";
pub fn client() -> Option<Value> {
    let local = config().ok()?.join("arch/calendar/credentials.json");
    // A malformed local override must not silently switch OAuth projects.
    let file = if local.try_exists().ok()? {
        local
    } else {
        env::var_os("ARCH_CALENDAR_CLIENT_FILE")
            .map(PathBuf::from)
            .unwrap_or_else(|| "/etc/arch/calendar-client.json".into())
    };
    let doc: Value = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
    let c = &doc["installed"];
    let id = c["client_id"].as_str()?;
    (id.ends_with(".apps.googleusercontent.com") && !s(&c["client_secret"]).is_empty())
        .then(|| c.clone())
}
pub fn keyring(op: &str, token: Option<&str>) -> Outcome<Zeroizing<String>> {
    let mut cmd = Command::new("/usr/bin/secret-tool");
    cmd.arg(op);
    if op == "store" {
        cmd.arg("--label=Arch Google Calendar");
    }
    let mut child = cmd
        .args(["application", "arch", "service", "google-calendar"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Keyring unavailable")?;
    if let Some(t) = token {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(t.as_bytes())
            .map_err(|_| "Keyring unavailable")?;
    }
    let out = child
        .wait_with_output()
        .map_err(|_| "Keyring unavailable")?;
    if !out.status.success() {
        return Err("Keyring unavailable");
    }
    Ok(Zeroizing::new(
        String::from_utf8(out.stdout).map_err(|_| "Keyring unavailable")?,
    ))
}
pub fn open(url: &str) -> Outcome<()> {
    use gio::glib::variant::ToVariant;
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)
        .map_err(|_| "Browser unavailable")?;
    let options = std::collections::HashMap::<String, gio::glib::Variant>::new();
    bus.call_sync(
        Some("org.freedesktop.portal.Desktop"),
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.OpenURI",
        "OpenURI",
        Some(&("", url, options).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        5000,
        gio::Cancellable::NONE,
    )
    .map_err(|_| "Browser unavailable")?;
    Ok(())
}
pub fn form(args: &[(&str, &str)]) -> String {
    args.iter()
        .map(|(k, v)| format!("{}={}", k, urlencoding::encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}
pub fn http(
    session: &soup::Session,
    url: &str,
    body: Option<String>,
    access: Option<&str>,
) -> Outcome<Value> {
    let msg = soup::Message::new(if body.is_some() { "POST" } else { "GET" }, url)
        .map_err(|_| "Sync failed")?;
    msg.set_flags(soup::MessageFlags::NO_REDIRECT);
    if let Some(data) = body {
        msg.set_request_body_from_bytes(
            Some("application/x-www-form-urlencoded"),
            Some(&soup::glib::Bytes::from_owned(data)),
        );
    }
    if let Some(token) = access {
        msg.request_headers()
            .ok_or("Sync failed")?
            .append("Authorization", &format!("Bearer {token}"));
    }
    let bytes = session
        .send_and_read(&msg, soup::gio::Cancellable::NONE)
        .map_err(|_| "Offline")?;
    let result = serde_json::from_slice::<Value>(&bytes);
    let v = result.as_ref().unwrap_or(&Value::Null);
    match msg.status_code() {
        200..=299 => result.map_err(|_| "Sync failed"),
        400 if v["error"] == "invalid_grant" => Err("Reconnect"),
        401 => Err("Reconnect"),
        403 if matches!(
            s(&v["error"]["errors"][0]["reason"]),
            "rateLimitExceeded" | "userRateLimitExceeded" | "quotaExceeded"
        ) =>
        {
            Err("Rate limited")
        }
        403 => Err("Permission denied"),
        404 => Err("Not found"),
        410 => Err("Gone"),
        429 => Err("Rate limited"),
        _ => Err("Sync failed"),
    }
}
fn random() -> Outcome<String> {
    let mut data = [0; 32];
    getrandom::fill(&mut data).map_err(|_| "Sign-in failed")?;
    Ok(URL_SAFE_NO_PAD.encode(data))
}
fn callback(line: &str, state: &str) -> Option<Outcome<String>> {
    let query = line.strip_prefix("GET /?")?.split_once(" HTTP/")?.0;
    let mut params = std::collections::HashMap::new();
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=')?;
        if params.insert(k, urlencoding::decode(v).ok()?).is_some() {
            return None;
        }
    }
    if params.get("state")? != state {
        return None;
    }
    if params.contains_key("error") {
        return Some(Err("Permission denied"));
    }
    Some(Ok(params.get("code")?.to_string()))
}
pub fn login(client: &Value, cancel: &AtomicBool) -> Outcome<String> {
    authorize(client, cancel, open, |args| token(&session(), client, args))
}

fn authorize(
    client: &Value,
    cancel: &AtomicBool,
    browser: impl FnOnce(&str) -> Outcome<()>,
    exchange: impl FnOnce(&[(&str, &str)]) -> Outcome<Value>,
) -> Outcome<String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|_| "Callback unavailable")?;
    listener
        .set_nonblocking(true)
        .map_err(|_| "Callback unavailable")?;
    let redirect = format!(
        "http://{}/",
        listener.local_addr().map_err(|_| "Callback unavailable")?
    );
    let state = random()?;
    let verifier = random()?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let query = form(&[
        ("client_id", s(&client["client_id"])),
        ("redirect_uri", &redirect),
        ("scope", SCOPE),
        ("response_type", "code"),
        ("access_type", "offline"),
        ("prompt", "consent"),
        ("state", &state),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
    ]);
    browser(&format!(
        "https://accounts.google.com/o/oauth2/v2/auth?{query}"
    ))?;
    let code = wait_for_code(listener, &state, cancel, Duration::from_secs(180))?;

    let response = exchange(&[
        ("grant_type", "authorization_code"),
        ("code", &code),
        ("redirect_uri", &redirect),
        ("code_verifier", &verifier),
    ])?;
    if cancel.load(Ordering::Acquire) {
        return Err("Cancelled");
    }
    if !s(&response["scope"]).split_whitespace().any(|x| x == SCOPE) {
        return Err("Permission denied");
    }
    response["refresh_token"]
        .as_str()
        .map(str::to_owned)
        .ok_or("Reconnect")
}

fn wait_for_code(
    listener: TcpListener,
    state: &str,
    cancel: &AtomicBool,
    timeout: Duration,
) -> Outcome<String> {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if cancel.load(Ordering::Acquire) {
            return Err("Cancelled");
        }
        let Ok((mut conn, _)) = listener.accept() else {
            thread::sleep(Duration::from_millis(100));
            continue;
        };
        let _ = conn.set_read_timeout(Some(Duration::from_millis(500)));
        let mut line = String::new();
        if BufReader::new((&conn).take(8192))
            .read_line(&mut line)
            .is_err()
        {
            continue;
        }
        let Some(code) = callback(&line, state) else {
            continue;
        };
        let _ = conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nCache-Control: no-store\r\nConnection: close\r\n\r\nReturn to Arch to check sign-in. You can close this tab.");
        return code;
    }
    Err("Sign-in timed out")
}
pub fn session() -> soup::Session {
    let session = soup::Session::new();
    session.set_timeout(20);
    session
}
pub fn token(session: &soup::Session, client: &Value, args: &[(&str, &str)]) -> Outcome<Value> {
    let mut fields = args.to_vec();
    fields.extend([
        ("client_id", s(&client["client_id"])),
        ("client_secret", s(&client["client_secret"])),
    ]);
    http(session, TOKEN, Some(form(&fields)), None)
}
pub fn logout() -> Outcome<()> {
    let refresh = keyring("lookup", None)?;
    keyring("clear", None)?;
    let _ = http(
        &session(),
        "https://oauth2.googleapis.com/revoke",
        Some(form(&[("token", refresh.trim())])),
        None,
    );
    Ok(())
}
#[test]
fn state_validation() {
    assert_eq!(
        callback("GET /?state=x&code=a%2Bb HTTP/1.1", "x"),
        Some(Ok("a+b".into()))
    );
    assert_eq!(callback("GET /?state=y&code=a HTTP/1.1", "x"), None);
    assert_eq!(callback("GET /?state=x&state=y&code=a HTTP/1.1", "x"), None);
    assert_eq!(
        callback("GET /?state=x&error=access_denied HTTP/1.1", "x"),
        Some(Err("Permission denied"))
    );
}

#[test]
fn loopback_success_cancel_and_timeout() {
    let bind = || {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.set_nonblocking(true).unwrap();
        l
    };
    let listener = bind();
    let addr = listener.local_addr().unwrap();
    let cancel = AtomicBool::new(false);
    let mut browser = std::net::TcpStream::connect(addr).unwrap();
    browser
        .write_all(b"GET /?code=fixture&state=valid HTTP/1.1\r\n\r\n")
        .unwrap();
    assert_eq!(
        wait_for_code(listener, "valid", &cancel, Duration::from_secs(1)).unwrap(),
        "fixture"
    );
    assert!(std::net::TcpStream::connect(addr).is_err());
    assert_eq!(
        wait_for_code(bind(), "valid", &cancel, Duration::ZERO),
        Err("Sign-in timed out")
    );
    cancel.store(true, Ordering::Release);
    assert_eq!(
        wait_for_code(bind(), "valid", &cancel, Duration::from_secs(1)),
        Err("Cancelled")
    );
}
#[test]
fn http_statuses() {
    for (code, body, expected) in [
        (400, r#"{"error":"invalid_grant"}"#, "Reconnect"),
        (401, "{}", "Reconnect"),
        (403, "{}", "Permission denied"),
        (
            403,
            r#"{"error":{"errors":[{"reason":"userRateLimitExceeded"}]}}"#,
            "Rate limited",
        ),
        (410, "{}", "Gone"),
        (429, "{}", "Rate limited"),
        (503, "{}", "Sync failed"),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let worker = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut input = [0; 2048];
            let _ = stream.read(&mut input);
            write!(
                stream,
                "HTTP/1.1 {code} Error\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        assert_eq!(http(&session(), &url, None, None), Err(expected));
        worker.join().unwrap();
    }
}

#[test]
fn authorization_round_trip_binds_pkce_and_scope() {
    let challenge = std::cell::RefCell::new(String::new());
    let client = json!({"client_id":"fixture"});
    let result = authorize(
        &client,
        &AtomicBool::new(false),
        |url| {
            let params: std::collections::HashMap<_, _> = url
                .split_once('?')
                .unwrap()
                .1
                .split('&')
                .map(|part| {
                    let (key, value) = part.split_once('=').unwrap();
                    (key, urlencoding::decode(value).unwrap().into_owned())
                })
                .collect();
            assert_eq!(params["scope"], SCOPE);
            assert_eq!(params["access_type"], "offline");
            assert_eq!(params["code_challenge_method"], "S256");
            assert_eq!(params["state"].len(), 43);
            challenge.replace(params["code_challenge"].clone());
            let address = params["redirect_uri"]
                .strip_prefix("http://")
                .unwrap()
                .trim_end_matches('/');
            assert!(address.starts_with("127.0.0.1:"));
            let mut stream = std::net::TcpStream::connect(address).unwrap();
            write!(
                stream,
                "GET /?state={}&code=fixture HTTP/1.1\r\n\r\n",
                params["state"]
            )
            .unwrap();
            Ok(())
        },
        |fields| {
            let args: std::collections::HashMap<_, _> = fields.iter().copied().collect();
            assert_eq!(args["code"], "fixture");
            assert_eq!(args["grant_type"], "authorization_code");
            assert_eq!(
                *challenge.borrow(),
                URL_SAFE_NO_PAD.encode(Sha256::digest(args["code_verifier"].as_bytes()))
            );
            Ok(json!({"scope":SCOPE,"refresh_token":"fixture"}))
        },
    );
    assert_eq!(result.as_deref(), Ok("fixture"));
}
