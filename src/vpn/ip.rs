use super::backend::{Reply, command};
use serde::Deserialize;
use std::net::IpAddr;

#[derive(Debug, Clone, Deserialize)]
pub struct PublicIp {
    pub ip: IpAddr,
    pub city: Option<String>,
    #[serde(rename = "region_name")]
    pub region: Option<String>,
    #[serde(rename = "country_iso")]
    pub country: Option<String>,
    #[serde(rename = "asn_org")]
    pub org: Option<String>,
    #[serde(rename = "time_zone")]
    pub timezone: Option<String>,
}
pub async fn fetch() -> Reply<PublicIp> {
    let body = command(
        "curl",
        &[
            "--silent",
            "--show-error",
            "--fail-with-body",
            "--connect-timeout",
            "5",
            "--max-time",
            "12",
            "--max-filesize",
            "65536",
            "--proto",
            "=https",
            "--header",
            "Accept: application/json",
            "https://ifconfig.co/json",
        ],
        15,
    )
    .await?;
    serde_json::from_str(&body)
        .map_err(|e| format!("IP information unavailable (invalid response): {e}"))
}
pub fn field(value: &Option<String>) -> &str {
    value
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("Unavailable")
}
pub fn flag(code: &str) -> String {
    if code.len() != 2 || !code.bytes().all(|b| b.is_ascii_alphabetic()) {
        return "⚑".into();
    }
    code.to_ascii_uppercase()
        .bytes()
        .filter_map(|c| char::from_u32(0x1f1e6 + u32::from(c - b'A')))
        .collect()
}
pub fn country_name(code: &str) -> String {
    #[derive(Deserialize)]
    struct Country {
        alpha_2: String,
        name: String,
        common_name: Option<String>,
    }
    #[derive(Deserialize)]
    struct Countries {
        #[serde(rename = "3166-1")]
        entries: Vec<Country>,
    }
    let Ok(bytes) = std::fs::read("/usr/share/iso-codes/json/iso_3166-1.json") else {
        return code.into();
    };
    let Ok(data) = serde_json::from_slice::<Countries>(&bytes) else {
        return code.into();
    };
    data.entries
        .into_iter()
        .find(|c| c.alpha_2.eq_ignore_ascii_case(code))
        .map(|c| c.common_name.unwrap_or(c.name))
        .unwrap_or_else(|| code.into())
}
// Only presentation metadata, never a server list. Unknown countries keep a
// neutral flag; region identifiers always come from the installed CLI.
pub fn region_flag(id: &str) -> String {
    let mut normalized = id.trim().to_ascii_lowercase();
    if let Some(location) = normalized.strip_prefix("smart (") {
        normalized = location
            .strip_suffix(')')
            .unwrap_or(location)
            .trim()
            .to_owned();
    }
    normalized = normalized.split_whitespace().collect::<Vec<_>>().join("-");
    use std::sync::OnceLock;
    static COUNTRIES: OnceLock<Vec<(String, String)>> = OnceLock::new();
    let countries = COUNTRIES.get_or_init(|| {
        #[derive(Deserialize)]
        struct Country {
            name: String,
            alpha_2: String,
            common_name: Option<String>,
        }
        #[derive(Deserialize)]
        struct Countries {
            #[serde(rename = "3166-1")]
            entries: Vec<Country>,
        }
        let mut names = Vec::new();
        if let Ok(bytes) = std::fs::read("/usr/share/iso-codes/json/iso_3166-1.json")
            && let Ok(data) = serde_json::from_slice::<Countries>(&bytes)
        {
            for c in data.entries {
                for name in [Some(c.name), c.common_name].into_iter().flatten() {
                    names.push((name.to_lowercase().replace(' ', "-"), c.alpha_2.clone()));
                }
            }
        }
        // CLI naming aliases for ISO country names, not server identifiers.
        for (name, code) in [
            ("usa", "US"),
            ("uk", "GB"),
            ("south-korea", "KR"),
            ("north-macedonia", "MK"),
            ("czech-republic", "CZ"),
            ("taiwan", "TW"),
            ("vietnam", "VN"),
            ("venezuela", "VE"),
            ("bolivia", "BO"),
            ("moldova", "MD"),
            ("tanzania", "TZ"),
            ("laos", "LA"),
            ("russia", "RU"),
            ("turkey", "TR"),
            ("brunei", "BN"),
            ("iran", "IR"),
            ("syria", "SY"),
        ] {
            names.push((name.into(), code.into()));
        }
        names.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
        names
    });
    countries
        .iter()
        .find_map(|(name, code)| {
            (normalized == *name || normalized.starts_with(&format!("{name}-"))).then(|| flag(code))
        })
        .unwrap_or_else(|| "⚑".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_json() {
        let ip: PublicIp =
            serde_json::from_str(r#"{"ip":"2001:db8::1","city":null,"country":"Japan","country_iso":"JP","region_name":"Tokyo","asn_org":"Example ISP","time_zone":"Asia/Tokyo","extra":true}"#)
                .unwrap();
        assert_eq!(ip.country.as_deref(), Some("JP"));
        assert_eq!(ip.region.as_deref(), Some("Tokyo"));
        assert_eq!(ip.org.as_deref(), Some("Example ISP"));
        assert_eq!(ip.timezone.as_deref(), Some("Asia/Tokyo"));
        assert_eq!(field(&ip.city), "Unavailable");
        assert!(serde_json::from_str::<PublicIp>(r#"{"ip":"invalid"}"#).is_err());
        assert!(serde_json::from_str::<PublicIp>(r#"{"error":{"title":"Rate limit"}}"#).is_err());
        assert_eq!(flag("JP"), "🇯🇵");
        assert_eq!(region_flag("Smart (Singapore CBD)"), "🇸🇬");
    }
}
