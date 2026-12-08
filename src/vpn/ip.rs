use super::express::backend::{Reply, command};
use serde::Deserialize;
use std::net::IpAddr;

#[derive(Debug, Clone, Deserialize)]
pub struct PublicIp {
    #[serde(skip, default = "ifconfig_source")]
    pub source: &'static str,
    pub ip: IpAddr,
    #[serde(rename = "country_iso")]
    pub country: Option<String>,
    #[serde(skip)]
    _unused: (),
    #[serde(rename = "asn_org")]
    pub org: Option<String>,
}
fn ifconfig_source() -> &'static str {
    "ifconfig.co"
}

#[derive(Deserialize)]
struct IpInfo {
    ip: IpAddr,
    country: Option<String>,
    org: Option<String>,
}

async fn lookup(url: &str, outline: bool) -> Reply<String> {
    let mut args = vec![
        "-q",
        "--silent",
        "--show-error",
        "--fail",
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
    ];
    if outline {
        args.extend([
            "--interface",
            "if!tun0",
            "--ipv4",
            "--noproxy",
            "*",
            "--doh-url",
            "https://1.1.1.1/dns-query",
        ]);
    }
    args.push(url);
    command("curl", &args, 15).await
}

async fn ifconfig(outline: bool) -> Reply<PublicIp> {
    let body = lookup("https://ifconfig.co/json", outline).await?;
    serde_json::from_str(&body).map_err(|e| format!("Invalid IP lookup response: {e}"))
}

pub async fn fetch() -> Reply<PublicIp> {
    ifconfig(false).await
}

pub async fn fetch_outline() -> Reply<PublicIp> {
    if let Ok(body) = lookup("https://ipinfo.io/json", true).await
        && let Ok(info) = serde_json::from_str::<IpInfo>(&body)
    {
        return Ok(PublicIp {
            source: "ipinfo.io",
            ip: info.ip,
            country: info.country,
            org: info.org,
            _unused: (),
        });
    }
    ifconfig(true).await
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
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_json() {
        let ip: PublicIp =
            serde_json::from_str(r#"{"ip":"2001:db8::1","city":null,"country":"Japan","country_iso":"JP","region_name":"Tokyo","asn_org":"Example ISP","time_zone":"Asia/Tokyo","extra":true}"#)
                .unwrap();
        assert_eq!(ip.country.as_deref(), Some("JP"));
        assert_eq!(ip.org.as_deref(), Some("Example ISP"));
        assert!(serde_json::from_str::<PublicIp>(r#"{"ip":"invalid"}"#).is_err());
        assert!(serde_json::from_str::<PublicIp>(r#"{"error":{"title":"Rate limit"}}"#).is_err());
        assert_eq!(flag("JP"), "🇯🇵");
    }
}
