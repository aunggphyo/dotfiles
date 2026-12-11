// SPDX-License-Identifier: GPL-3.0-or-later
// Based on Weather.py by KoolDots / LinuxBeginnings.
use crate::common::{Result, home, read_json};
use serde_json::{Value, json};
use std::{
    env,
    path::Path,
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

type Coordinates = (f64, f64);

fn env_or(key: &str, default: &str) -> String {
    env::var(key).unwrap_or_else(|_| default.to_owned())
}

fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.trim().parse().ok())
        .filter(|value| value.is_finite())
}

fn coordinates(value: &Value) -> Option<Coordinates> {
    Some((number(&value["latitude"])?, number(&value["longitude"])?))
}

fn coordinates_from_strings(lat: &str, lon: &str) -> Option<Coordinates> {
    let lat: f64 = lat.trim().parse().ok()?;
    let lon: f64 = lon.trim().parse().ok()?;
    ((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)).then_some((lat, lon))
}

fn request(url: &str, params: &[(&str, &str)]) -> Option<Value> {
    let mut curl = Command::new("curl");
    curl.args([
        "-fsSL",
        "--max-time",
        "8",
        "--user-agent",
        "KoolDots weather/1.0",
        "--header",
        "Accept: application/json",
        "--get",
        url,
    ]);
    for (key, value) in params {
        curl.arg("--data-urlencode").arg(format!("{key}={value}"));
    }
    let debug = !matches!(
        env_or("WEATHER_DEBUG", "0").to_lowercase().as_str(),
        "0" | "false" | "no"
    );
    if debug {
        curl.stderr(Stdio::inherit());
    }
    let output = curl.output().ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice(&output.stdout).ok()
}

fn resolve_coords(place: &str, lang: &str, cache: &Value, fresh: bool) -> Coordinates {
    if let (Ok(lat), Ok(lon)) = (env::var("WEATHER_LAT"), env::var("WEATHER_LON")) {
        if let Some(explicit) = coordinates_from_strings(&lat, &lon) {
            return explicit;
        }
        eprintln!("Invalid WEATHER_LAT/WEATHER_LON");
    }
    if !place.is_empty()
        && let Some(coords) = request(
            "https://geocoding-api.open-meteo.com/v1/search",
            &[
                ("name", place),
                ("count", "1"),
                ("language", lang),
                ("format", "json"),
            ],
        )
        .and_then(|value| coordinates(&value["results"][0]))
    {
        return coords;
    }
    if fresh && let Some(coords) = coordinates(&cache["forecast"]) {
        return coords;
    }
    if let Some(coords) = request("https://ipwho.is/", &[])
        .filter(|value| value["success"].as_bool() == Some(true))
        .and_then(|value| coordinates(&value))
        .or_else(|| request("https://ipapi.co/json", &[]).and_then(|value| coordinates(&value)))
    {
        return coords;
    }
    (0.0, 0.0)
}

fn parts(values: &[&Value]) -> Option<String> {
    let parts: Vec<_> = values
        .iter()
        .filter_map(|value| value.as_str())
        .filter(|s| !s.is_empty())
        .collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

fn reverse_place(lat: &str, lon: &str, lang: &str) -> Option<String> {
    if let Some(place) = request(
        "https://nominatim.openstreetmap.org/reverse",
        &[
            ("lat", lat),
            ("lon", lon),
            ("format", "jsonv2"),
            ("accept-language", lang),
        ],
    ) {
        let address = &place["address"];
        let name = [
            &place["name"],
            &address["city"],
            &address["town"],
            &address["village"],
            &address["hamlet"],
        ]
        .into_iter()
        .find(|value| value.as_str().is_some_and(|s| !s.is_empty()))
        .unwrap_or(&Value::Null);
        if let Some(parts) = parts(&[name, &address["state"], &address["country"]]) {
            return Some(parts);
        }
    }
    let value = request(
        "https://geocoding-api.open-meteo.com/v1/reverse",
        &[
            ("latitude", lat),
            ("longitude", lon),
            ("language", lang),
            ("format", "json"),
        ],
    )?;
    let place = &value["results"][0];
    parts(&[&place["name"], &place["admin1"], &place["country"]])
}

fn fetch((lat, lon): Coordinates, place: &str, lang: &str, units: &str, now: f64) -> Option<Value> {
    let (lat, lon) = (lat.to_string(), lon.to_string());
    let (temp, wind, precip) = if units == "imperial" {
        ("fahrenheit", "mph", "inch")
    } else {
        ("celsius", "kmh", "mm")
    };
    let forecast = request(
        "https://api.open-meteo.com/v1/forecast",
        &[
            ("latitude", &lat), ("longitude", &lon),
            ("current", "temperature_2m,apparent_temperature,relative_humidity_2m,wind_speed_10m,wind_direction_10m,weather_code,visibility,precipitation,pressure_msl,is_day"),
            ("hourly", "precipitation_probability"), ("daily", "temperature_2m_max,temperature_2m_min"),
            ("timezone", "auto"), ("temperature_unit", temp), ("wind_speed_unit", wind),
            ("precipitation_unit", precip),
        ],
    ).filter(|value| value["current"].is_object())?;
    let aqi = request(
        "https://air-quality-api.open-meteo.com/v1/air-quality",
        &[
            ("latitude", &lat),
            ("longitude", &lon),
            ("current", "european_aqi"),
            ("timezone", "auto"),
        ],
    );
    let place = if place.is_empty() {
        reverse_place(&lat, &lon, lang)
    } else {
        Some(place.to_owned())
    };
    Some(
        json!({"forecast": forecast, "aqi": aqi, "place": place, "timestamp": now, "units": units}),
    )
}

fn icon(code: i64, day: bool) -> &'static str {
    let (day_icon, night_icon) = match code {
        0 => (crate::icons::glyph("sun"), crate::icons::glyph("moon")),
        1 | 2 | 3 | 45 | 48 => (
            crate::icons::glyph("cloud-sun"),
            crate::icons::glyph("cloud-moon"),
        ),
        51 | 53 | 55 | 61 | 63 | 65 | 80 | 81 | 82 => (
            crate::icons::glyph("cloud-rain"),
            crate::icons::glyph("cloud-rain"),
        ),
        56 | 57 | 66 | 67 | 71 | 73 | 75 | 77 | 85 | 86 => (
            crate::icons::glyph("cloud-snow"),
            crate::icons::glyph("cloud-snow"),
        ),
        95 | 96 | 99 => (
            crate::icons::glyph("cloud-lightning"),
            crate::icons::glyph("cloud-lightning"),
        ),
        _ => (crate::icons::glyph("cloud"), crate::icons::glyph("cloud")),
    };
    if day { day_icon } else { night_icon }
}

fn status(code: i64) -> &'static str {
    match code {
        0 => "Clear sky",
        1 => "Mainly clear",
        2 => "Partly cloudy",
        3 => "Overcast",
        45 => "Fog",
        48 => "Depositing rime fog",
        51 => "Light drizzle",
        53 => "Moderate drizzle",
        55 => "Dense drizzle",
        56 => "Freezing drizzle",
        57 => "Freezing drizzle",
        61 => "Light rain",
        63 => "Moderate rain",
        65 => "Heavy rain",
        66 => "Freezing rain",
        67 => "Freezing rain",
        71 => "Slight snow",
        73 => "Moderate snow",
        75 => "Heavy snow",
        77 => "Snow grains",
        80 => "Rain showers",
        81 => "Rain showers",
        82 => "Violent rain showers",
        85 => "Snow showers",
        86 => "Heavy snow showers",
        95 => "Thunderstorm",
        96 => "Thunderstorm w/ hail",
        99 => "Thunderstorm w/ hail",
        _ => "Unknown",
    }
}

fn hourly_precip(forecast: &Value) -> String {
    let hourly = &forecast["hourly"];
    let start = forecast["current"]["time"]
        .as_str()
        .and_then(|time| {
            hourly["time"]
                .as_array()?
                .iter()
                .position(|entry| entry.as_str() == Some(time))
        })
        .unwrap_or(0);
    let Some(probabilities) = hourly["precipitation_probability"].as_array() else {
        return String::new();
    };
    let values: Vec<_> = probabilities
        .iter()
        .skip(start)
        .take(6)
        .map(|value| number(value).map_or_else(|| "-".into(), |n| format!("{}%", n as i64)))
        .collect();
    if values.is_empty() {
        String::new()
    } else {
        format!("􀀞 (next 6h) {}", values.join(" "))
    }
}

fn measurement(value: &Value, unit: &str) -> String {
    number(value).map_or_else(String::new, |n| {
        format!("{}{unit}", n.round_ties_even() as i64)
    })
}

fn render(cache: &Value, coords: Coordinates, place: &str) -> (Value, String) {
    let forecast = &cache["forecast"];
    let current = &forecast["current"];
    let current_units = &forecast["current_units"];
    let get_measurement =
        |key| measurement(&current[key], current_units[key].as_str().unwrap_or(""));
    let mut temp = get_measurement("temperature_2m");
    if temp.is_empty() {
        temp = "N/A".into();
    }
    let mut feels = get_measurement("apparent_temperature");
    if !feels.is_empty() {
        feels = format!("Feels like {feels}");
    }
    let code = number(&current["weather_code"]).map_or(-1, |n| n as i64);
    let day = number(&current["is_day"]).is_none_or(|n| n as i64 != 0);
    let icon = icon(code, day);
    let status = status(code);

    let unit = forecast["daily_units"]["temperature_2m_min"]
        .as_str()
        .or_else(|| current_units["temperature_2m"].as_str())
        .unwrap_or("");
    let low = measurement(&forecast["daily"]["temperature_2m_min"][0], unit);
    let high = measurement(&forecast["daily"]["temperature_2m_max"][0], unit);
    let range = if low.is_empty() || high.is_empty() {
        String::new()
    } else {
        format!("􀁒  {low}\t\t􀁒  {high}")
    };

    let wind = get_measurement("wind_speed_10m");
    let humidity = number(&current["relative_humidity_2m"])
        .map_or_else(String::new, |n| format!("{}%", n as i64));
    let visibility = number(&current["visibility"]).map_or_else(String::new, |n| {
        if cache["units"] == "imperial" {
            format!("{:.1} mi", n / 1609.344)
        } else {
            format!("{:.1} km", n / 1000.0)
        }
    });
    let aqi = number(&cache["aqi"]["current"]["european_aqi"])
        .map_or_else(|| "AQI N/A".into(), |n| format!("AQI {}", n as i64));
    let precip = hourly_precip(forecast);
    let fallback = format!("{:.3}, {:.3}", coords.0, coords.1);
    let place = if place.is_empty() {
        cache["place"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(&fallback)
    } else {
        place
    };
    let location = format!(
        "{}  {place}",
        env_or("WEATHER_LOC_ICON", crate::icons::glyph("map-pin"))
    );
    let markup = matches!(
        env_or("WEATHER_TOOLTIP_MARKUP", "0")
            .to_lowercase()
            .as_str(),
        "1" | "true" | "yes"
    );
    let text = format!("{icon}  {temp}");
    let tooltip = if markup {
        let escape = crate::common::escape_markup;
        let tag = |name: &str, value: &str| {
            if value.is_empty() {
                String::new()
            } else {
                format!("<{name}>{}</{name}>", escape(value))
            }
        };
        format!(
            "\t\t<span size=\"xx-large\">{}</span>\t\t\n<big> {icon}</big>\n{}\n{}\n{}\n\n{}\n{}\t{}\n{}\t{}{}",
            escape(&temp),
            tag("b", status),
            escape(&location),
            tag("small", &feels),
            tag("b", &range),
            escape(&spaced(&wind)),
            escape(&spaced(&humidity)),
            escape(&spaced(&visibility)),
            escape(&aqi),
            tag("i", &precip)
        )
    } else {
        let air = format!("{visibility} {aqi}");
        let wind_humidity = format!("{} {}", spaced(&wind), spaced(&humidity));
        [
            text.as_str(),
            status,
            &location,
            &feels,
            &range,
            wind_humidity.trim(),
            air.trim(),
            &precip,
        ]
        .into_iter()
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
    };
    let mut simple = format!("{place}\n{icon}  {status}\n􀁒  {temp} ({feels})\n");
    for (icon, value) in [
        (crate::icons::glyph("wind"), &wind),
        (crate::icons::glyph("droplets"), &humidity),
    ] {
        if !value.is_empty() {
            simple.push_str(&format!("{icon} {} \n", spaced(value)));
        }
    }
    simple.push_str(&format!("􀀦 {} {aqi}\n", spaced(&visibility)));
    (
        json!({"text": text, "alt": status, "tooltip": tooltip,
        "class": format!("wmo-{code} {}", if day { "day" } else { "night" })}),
        simple,
    )
}

fn spaced(value: &str) -> String {
    if value.is_empty() {
        String::new()
    } else {
        format!("  {value}")
    }
}

fn save(path: &Path, bytes: &[u8]) {
    if let Err(error) = crate::common::write_atomic(path, bytes) {
        eprintln!("Could not write {}: {error}", path.display());
    }
}

pub fn main() -> Result<()> {
    let dir = home()?.join(".cache");
    let path = dir.join("open_meteo_cache.json");
    let cache: Value = read_json(&path).unwrap_or_default();
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs_f64();
    let ttl = env_or("WEATHER_CACHE_TTL", "300")
        .parse::<f64>()
        .unwrap_or(300.0);
    let units = env_or("WEATHER_UNITS", "metric").trim().to_lowercase();
    let place = env_or("WEATHER_PLACE", "");
    let place = place.trim();
    let lang = env_or("WEATHER_LANG", "en");
    let valid = cache["forecast"]["current"].is_object();
    let fresh = valid
        && cache["units"] == units
        && number(&cache["timestamp"]).is_some_and(|time| now - time <= ttl);
    let coords = resolve_coords(place, &lang, &cache, fresh);
    let nearby = coordinates(&cache["forecast"])
        .is_none_or(|(lat, lon)| (lat - coords.0).abs() <= 0.1 && (lon - coords.1).abs() <= 0.1);
    let data = if fresh && nearby {
        cache
    } else if let Some(fetched) = fetch(coords, place, &lang, &units, now) {
        save(&path, &serde_json::to_vec(&fetched)?);
        fetched
    } else if valid {
        cache
    } else {
        println!(
            "{}",
            json!({"text": "􀀛  N/A", "alt": "Unavailable", "tooltip": "Weather unavailable", "class": "unavailable"})
        );
        return Ok(());
    };
    let (output, simple) = render(&data, coords, place);
    save(&dir.join(".weather_cache"), simple.as_bytes());
    println!("{output}");
    Ok(())
}
