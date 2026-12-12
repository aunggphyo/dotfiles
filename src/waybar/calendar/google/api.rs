use super::*;
use chrono::{DateTime, Days, Local, NaiveDate};
use urlencoding::encode;
const BASE: &str = "https://www.googleapis.com/calendar/v3";
const HOLIDAY: &str = "#holiday@group.v.calendar.google.com";
pub fn countries(calendars: &Value) -> Value {
    let mut result = json!({});
    for (name, id) in [
        ("Myanmar", "mm"),
        ("Australia", "australian"),
        ("Bangladesh", "bd"),
        ("Canada", "canadian"),
        ("China", "china"),
        ("France", "french"),
        ("Germany", "german"),
        ("Hong Kong", "hong_kong"),
        ("India", "indian"),
        ("Indonesia", "indonesian"),
        ("Japan", "japanese"),
        ("Malaysia", "malaysia"),
        ("New Zealand", "new_zealand"),
        ("Philippines", "philippines"),
        ("Singapore", "singapore"),
        ("Spain", "spain"),
        ("Taiwan", "taiwan"),
        ("Thailand", "th"),
        ("United Kingdom", "uk"),
        ("United States", "usa"),
        ("Vietnam", "vietnamese"),
    ] {
        result[format!("en.{id}{HOLIDAY}")] = json!(name);
    }
    for c in items(calendars) {
        let id = s(&c["id"]);
        if id.ends_with(HOLIDAY) && result.get(id).is_none() {
            result[id] = c["summary"].clone();
        }
    }
    result
}
pub struct Access {
    token: zeroize::Zeroizing<String>,
    expires: Instant,
}
impl Default for Access {
    fn default() -> Self {
        Self {
            token: zeroize::Zeroizing::new(String::new()),
            expires: Instant::now(),
        }
    }
}
struct Api<'a> {
    session: soup::Session,
    client: &'a Value,
    access: &'a mut Access,
    cancel: &'a AtomicBool,
}
impl Api<'_> {
    fn refresh(&mut self) -> Outcome<()> {
        let refresh = auth::keyring("lookup", None)?;
        let data = auth::token(
            &self.session,
            self.client,
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh.trim()),
            ],
        )?;
        self.access.token =
            zeroize::Zeroizing::new(data["access_token"].as_str().ok_or("Reconnect")?.into());
        self.access.expires = Instant::now()
            + Duration::from_secs(
                data["expires_in"]
                    .as_u64()
                    .unwrap_or(3600)
                    .saturating_sub(60),
            );
        Ok(())
    }
    fn get(&mut self, path: &str) -> Outcome<Value> {
        if self.cancel.load(Ordering::Acquire) {
            return Err("Cancelled");
        }
        if Instant::now() >= self.access.expires {
            self.refresh()?
        }
        let url = format!("{BASE}/{path}");
        match auth::http(&self.session, &url, None, Some(&self.access.token)) {
            Err("Reconnect") => {
                self.refresh()?;
                auth::http(&self.session, &url, None, Some(&self.access.token))
            }
            r => r,
        }
    }
}
fn pages(
    path: &str,
    mut fetch: impl FnMut(&str) -> Outcome<Value>,
) -> Outcome<(Vec<Value>, Value)> {
    let mut all = vec![];
    let mut url = path.to_owned();
    loop {
        let mut page = fetch(&url)?;
        if let Some(rows) = page["items"].as_array_mut() {
            all.append(rows)
        }
        let Some(next) = page["nextPageToken"].as_str() else {
            return Ok((all, page["nextSyncToken"].take()));
        };
        url = format!("{path}&pageToken={}", encode(next));
    }
}
fn merge(mut old: Value, changes: Vec<Value>, token: Value) -> Outcome<Value> {
    if token.as_str().is_none() {
        return Err("Sync failed");
    }
    if !old["events"].is_object() {
        old = json!({"events":{}})
    }
    let map = old["events"].as_object_mut().unwrap();
    for mut row in changes {
        let id = row["id"].as_str().ok_or("Sync failed")?.to_owned();
        if row["status"] == "cancelled" {
            map.remove(&id);
            continue;
        }
        if row["start"].is_null() || row["end"].is_null() {
            return Err("Sync failed");
        }
        // Do not retain free-form descriptions, attendee lists or meeting details.
        let label = s(&row["description"])
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        row["public"] = json!(matches!(
            label.as_str(),
            "public holiday" | "national holiday" | "federal holiday"
        ));
        row.as_object_mut().unwrap().retain(|k, _| {
            matches!(
                k.as_str(),
                "start" | "end" | "summary" | "htmlLink" | "colorId" | "public" | "reminders"
            )
        });
        map.insert(id, row);
    }
    old["token"] = token;
    Ok(old)
}
fn events(
    mut fetch: impl FnMut(&str) -> Outcome<Value>,
    id: &str,
    old: Value,
    from: &str,
    to: &str,
) -> Outcome<Value> {
    let base = format!("calendars/{}/events", encode(id));
    let url = format!(
        "{base}?singleEvents=true&showDeleted=true&maxResults=1000&fields=nextPageToken,nextSyncToken,items(id,status,start,end,summary,description,htmlLink,colorId,reminders)"
    );
    let full = format!("{url}&timeMin={}&timeMax={}", encode(from), encode(to));
    let (previous, (mut changes, token)) = if let Some(t) = old["token"].as_str() {
        match pages(&format!("{url}&syncToken={}", encode(t)), &mut fetch) {
            Err("Gone") => (Value::Null, pages(&full, &mut fetch)?),
            result => (old, result?),
        }
    } else {
        (Value::Null, pages(&full, &mut fetch)?)
    };
    for row in &mut changes {
        if row["status"] != "cancelled" && (row["start"].is_null() || row["end"].is_null()) {
            *row = match fetch(&format!("{base}/{}", encode(s(&row["id"])))) {
                Err("Gone" | "Not found") => json!({"id":row["id"],"status":"cancelled"}),
                r => r?,
            }
        }
    }
    merge(previous, changes, token)
}
pub fn sync(
    access: &mut Access,
    client: &Value,
    mut cache: Value,
    prefs: &Value,
    cancel: &AtomicBool,
) -> Outcome<Value> {
    let mut api = Api {
        session: auth::session(),
        client,
        access,
        cancel,
    };
    let (mut calendars, _) = pages(
        "users/me/calendarList?maxResults=250&showHidden=true&fields=nextPageToken,items(id,summary,primary,backgroundColor,selected,accessRole,defaultReminders)",
        |u| api.get(u),
    )?;
    let now = Local::now();
    let epoch = now.format("%Y-%m").to_string();
    if cache["epoch"] != epoch {
        let from = now - Days::new(400);
        let to = now + Days::new(400);
        cache = json!({"epoch":epoch,"from":from.to_rfc3339(),"to":to.to_rfc3339(),
            "first":(from.date_naive()+Days::new(1)).to_string(),"last":to.date_naive().to_string()});
    }
    cache["colors"] = api.get("colors")?["event"].take();
    let country = s(&prefs["country"]);
    let want = prefs["holidays"] == true;
    let subscribed = calendars.iter().any(|c| c["id"] == country);
    if want && !subscribed && countries(&json!([])).get(country).is_some() {
        calendars.push(json!({"id":country,"summary":countries(&json!([]))[country]}));
    }
    let mut data = json!({});
    cache["subscribe"] = json!(want);
    for c in &mut calendars {
        let id = c["id"].as_str().ok_or("Sync failed")?.to_owned();
        let holiday = id.ends_with(HOLIDAY);
        c["holiday"] = json!(holiday);
        if holiday && (!want || id != country) {
            continue;
        }
        if c["accessRole"] == "freeBusyReader" {
            continue;
        }
        let previous = cache["data"][&id].take();
        match events(
            |url| api.get(url),
            &id,
            previous,
            s(&cache["from"]),
            s(&cache["to"]),
        ) {
            Err("Permission denied" | "Not found") if holiday => continue,
            result => data[&id] = result?,
        }
        if holiday {
            cache["subscribe"] = json!(false)
        }
    }
    cache["calendars"] = json!(calendars);
    cache["data"] = data;
    cache["country"] = prefs["country"].clone();
    cache["holidays"] = prefs["holidays"].clone();
    Ok(cache)
}
fn day(v: &Value) -> Option<NaiveDate> {
    s(&v["date"]).parse().ok()
}
fn time(v: &Value) -> Option<DateTime<Local>> {
    DateTime::parse_from_rfc3339(s(&v["dateTime"]))
        .ok()
        .map(|t| t.with_timezone(&Local))
}
pub fn safe_link(link: &str) -> bool {
    if link
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
        || gio::glib::Uri::parse(link, gio::glib::UriFlags::NONE).is_err()
    {
        return false;
    }
    let Some(path) = link
        .strip_prefix("https://www.google.com/calendar/")
        .or_else(|| link.strip_prefix("https://calendar.google.com/calendar/"))
    else {
        return false;
    };
    let path = match path.strip_prefix("u/") {
        Some(rest) => match rest.split_once('/') {
            Some((account, path))
                if !account.is_empty() && account.bytes().all(|c| c.is_ascii_digit()) =>
            {
                path
            }
            _ => return false,
        },
        None => path,
    };
    let valid_id = |id: &str| {
        id.bytes().any(|c| c.is_ascii_alphanumeric())
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_-+=/".contains(&c))
    };
    let path = path.split('#').next().unwrap_or_default();
    if let Some(query) = path.strip_prefix("event?") {
        let mut ids = query.split('&').filter_map(|arg| arg.strip_prefix("eid="));
        return ids
            .next()
            .and_then(|id| urlencoding::decode(id).ok())
            .is_some_and(|id| valid_id(&id))
            && ids.next().is_none();
    }
    path.strip_prefix("event/")
        .or_else(|| path.strip_prefix("r/event/"))
        .and_then(|rest| rest.split('?').next())
        .is_some_and(|id| !id.contains('/') && valid_id(id))
}
fn span(e: &Value) -> Option<(NaiveDate, NaiveDate, i64, String)> {
    if let Some(start) = day(&e["start"]) {
        return Some((
            start,
            day(&e["end"])?,
            start
                .and_hms_opt(0, 0, 0)?
                .and_local_timezone(Local)
                .earliest()?
                .timestamp(),
            "All day".into(),
        ));
    }
    let a = time(&e["start"])?;
    let b = time(&e["end"])?;
    let last = (b - chrono::Duration::nanoseconds(1))
        .date_naive()
        .max(a.date_naive());
    let fmt = if a.date_naive() == b.date_naive() {
        "%H:%M"
    } else {
        "%b %d %H:%M"
    };
    Some((
        a.date_naive(),
        last.succ_opt()?,
        a.timestamp(),
        format!("{} – {}", a.format(fmt), b.format(fmt)),
    ))
}
pub fn view(cache: &Value, p: &Value) -> Value {
    let mut days = json!({});
    let mut alarms = vec![];
    let mut account = "";
    let mut calendars = vec![];
    let mut events = vec![];
    for c in items(&cache["calendars"]) {
        let id = s(&c["id"]);
        let holiday = c["holiday"] == true;
        if c["primary"] == true {
            account = id
        }
        let visible = p["visible"][id]
            .as_bool()
            .unwrap_or(c["selected"] != false || c["primary"] == true);
        if !holiday && c["accessRole"] != "freeBusyReader" {
            calendars.push(json!({"id":id,"name":c["summary"],"visible":visible}))
        }
        let hidden = if holiday {
            p["holidays"] != true || p["country"] != id
        } else {
            !visible || p["personal"] != true
        };
        if hidden {
            continue;
        }
        let Some(rows) = cache["data"][id]["events"].as_object() else {
            continue;
        };
        for (key, e) in rows {
            let Some((first, end, start, label)) = span(e) else {
                continue;
            };
            let all = day(&e["start"]).is_some();
            let color = cache["colors"][s(&e["colorId"])]["background"]
                .as_str()
                .or(c["backgroundColor"].as_str())
                .unwrap_or("");
            let link = s(&e["htmlLink"]);
            let row = json!({"title":e["summary"].as_str().unwrap_or("(Untitled)"),"time":label,"color":color,
                "holiday":holiday && e["public"]==true,"observance":holiday && e["public"]!=true,"url":if safe_link(link){link}else{""}});
            if p["reminders"] == true {
                let reminders = if e["reminders"]["useDefault"] == true {
                    &c["defaultReminders"]
                } else {
                    &e["reminders"]["overrides"]
                };
                for r in items(reminders).filter(|r| r["method"] == "popup") {
                    if let Some(minutes) = r["minutes"].as_i64().filter(|m| (0..=40320).contains(m))
                    {
                        let due = start - minutes * 60;
                        alarms.push(json!({"key":format!("{id}/{key}/{due}"),"due":due,"row":row}));
                    }
                }
            }
            events.push((!all, start, first, end, row));
        }
    }
    alarms.sort_by_key(|a| a["due"].as_i64());
    events.sort_by_key(|x| (x.0, x.1));
    for (_, _, mut d, end, row) in events {
        if let Ok(bound) = s(&cache["first"]).parse::<NaiveDate>() {
            d = d.max(bound)
        }
        while d < end && d.to_string().as_str() < s(&cache["last"]) {
            let v = &mut days[d.to_string()];
            if v.is_null() {
                *v = json!([])
            }
            v.as_array_mut().unwrap().push(row.clone());
            d = d + Days::new(1);
        }
    }
    json!({"account":account,"calendars":calendars,"days":days,"alarms":alarms,"prefs":p,"countries":countries(&cache["calendars"]),
        "incomplete":p["holidays"]==true && (cache["holidays"]!=true || cache["country"]!=p["country"] || cache["subscribe"]==true),
        "subscribe":p["holidays"]==true && cache["holidays"]==true && cache["country"]==p["country"] && cache["subscribe"]==true,
        "first":cache["first"],"last":cache["last"]})
}

#[cfg(test)]
mod tests {
    use super::*;
    fn event(id: &str) -> Value {
        json!({"id":id,"summary":id,"start":{"date":"2026-04-13"},"end":{"date":"2026-04-15"}})
    }
    #[test]
    fn full_then_incremental_then_gone() {
        let mut calls = 0;
        let first = events(
            |path| {
                calls += 1;
                assert!(path.contains("singleEvents=true") && path.contains("timeMin="));
                if calls == 1 {
                    Ok(json!({"items":[event("series_1")],"nextPageToken":"a+b"}))
                } else {
                    assert!(path.contains("pageToken=a%2Bb"));
                    Ok(json!({"items":[event("series_2")],"nextSyncToken":"token"}))
                }
            },
            "a/b",
            Value::Null,
            "from",
            "to",
        )
        .unwrap();
        let mut exception = event("series_2");
        exception["summary"] = json!("Moved");
        let second=events(|path|{
            assert!(path.contains("syncToken=token") && !path.contains("timeMin"));
            Ok(json!({"items":[{"id":"series_1","status":"cancelled"},exception],"nextSyncToken":"second"}))
        },"a/b",first,"from","to").unwrap();
        assert!(second["events"]["series_1"].is_null());
        assert_eq!(second["events"]["series_2"]["summary"], "Moved");
        let full = events(
            |path| {
                if path.contains("syncToken=second") {
                    Err("Gone")
                } else if path.ends_with("/single") {
                    Ok(event("single"))
                } else {
                    assert!(path.contains("timeMax=to"));
                    Ok(json!({"items":[{"id":"single"}],"nextSyncToken":"third"}))
                }
            },
            "a/b",
            second,
            "from",
            "to",
        )
        .unwrap();
        assert_eq!(full["events"].as_object().unwrap().len(), 1);
        assert_eq!(full["events"]["single"]["summary"], "single");
    }
    #[test]
    fn offline_and_rate_limit_keep_last_complete_snapshot() {
        let saved = merge(Value::Null, vec![event("original")], json!("cursor")).unwrap();
        for reason in [
            "Offline",
            "Rate limited",
            "Permission denied",
            "Reconnect",
            "Sync failed",
        ] {
            let result = events(|_| Err(reason), "id", saved.clone(), "a", "b");
            assert_eq!(result, Err(reason));
            assert_eq!(saved["token"], "cursor");
        }
        assert!(merge(saved, vec![], Value::Null).is_err());
    }
    #[test]
    fn local_day_boundaries() {
        let local = DateTime::parse_from_rfc3339("2026-04-13T23:00:00-07:00")
            .unwrap()
            .with_timezone(&Local);
        assert_eq!(
            time(&json!({"dateTime":"2026-04-14T06:00:00Z"})),
            Some(local)
        );
        let date = local.date_naive();
        let start = date
            .and_hms_opt(19, 0, 0)
            .unwrap()
            .and_local_timezone(Local)
            .unwrap();
        let end = (date + Days::new(1))
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_local_timezone(Local)
            .unwrap();
        let (a, b, _, _) = span(
            &json!({"start":{"dateTime":start.to_rfc3339()},"end":{"dateTime":end.to_rfc3339()}}),
        )
        .unwrap();
        assert_eq!((a, b), (date, date + Days::new(1)));
    }
    #[test]
    fn agenda_visibility_colors_reminders_and_holidays() {
        let mut public = event("Public");
        public["htmlLink"] = json!("https://www.google.com/calendar/event?eid=holiday");
        public["description"] = json!("Public holiday\nDetails");
        let mut other = event("Other");
        other["description"] = json!("Observance");
        let mut personal = event("Personal");
        personal["htmlLink"] =
            json!("https://calendar.google.com/calendar/u/1/event?eid=instance_20260413&ctz=UTC");
        personal["colorId"] = json!("7");
        personal["reminders"] = json!({"useDefault":true});
        let mut cache = json!({"first":"2026-04-01","last":"2026-05-01","colors":{"7":{"background":"#123456"}},
            "calendars":[{"id":"me","primary":true,"defaultReminders":[{"method":"popup","minutes":15}]},
            {"id":"country","holiday":true},{"id":"work","backgroundColor":"#654321"}]});
        cache["data"]["country"] = merge(Value::Null, vec![public, other], json!("1")).unwrap();
        cache["data"]["me"] = merge(Value::Null, vec![personal], json!("2")).unwrap();
        let timed = |h| json!({"id":format!("work{h}"),"start":{"dateTime":format!("2026-04-13T{h}:00:00Z")},"end":{"dateTime":format!("2026-04-13T{h}:30:00Z")},"reminders":{"overrides":[{"method":"popup","minutes":5}]}});
        cache["data"]["work"] = merge(Value::Null, vec![timed(11), timed(10)], json!("3")).unwrap();
        let mut prefs =
            json!({"personal":true,"holidays":true,"country":"country","reminders":true});
        let result = view(&cache, &prefs);
        assert_eq!(items(&result["alarms"]).count(), 3);
        let rows = &result["days"]["2026-04-13"];
        assert_eq!(rows[0]["color"], "#123456");
        assert_eq!(
            rows[0]["url"],
            "https://calendar.google.com/calendar/u/1/event?eid=instance_20260413&ctz=UTC"
        );
        assert_eq!(
            rows[1]["url"],
            "https://www.google.com/calendar/event?eid=holiday"
        );
        assert_eq!(rows[1]["holiday"], true);
        assert_eq!(rows[2]["observance"], true);
        assert_eq!(
            items(&result["days"]["2026-04-14"])
                .filter(|r| r["time"] == "All day")
                .count(),
            3
        );
        assert!(result["days"]["2026-04-15"].is_null());
        prefs["personal"] = json!(false);
        assert_eq!(
            items(&view(&cache, &prefs)["days"]["2026-04-13"]).count(),
            2
        );
        prefs["holidays"] = json!(false);
        assert_eq!(view(&cache, &prefs)["days"], json!({}));
    }
    #[test]
    fn links_are_google_event_urls_only() {
        assert!(safe_link("https://www.google.com/calendar/event?eid=abc"));
        assert!(safe_link(
            "https://calendar.google.com/calendar/u/2/r/event/abc_123"
        ));
        for bad in [
            "",
            "https://calendar.google.com/calendar/event?eid=",
            "https://calendar.google.com/calendar/event?eid=abc&ction=1&eid=xyz",
            "https://calendar.google.com/calendar/event?foo=bar",
            "https://calendar.google.com/calendar/event/../settings",
            "https://calendar.google.com/calendar/event?eid=%00",
            "http://calendar.google.com/calendar/event?eid=a",
            "https://calendar.google.com.evil.org/calendar/event?",
            "https://www.google.com/url?q=https://example.com",
            "file:///tmp/calendar",
        ] {
            assert!(!safe_link(bad))
        }
    }
}
