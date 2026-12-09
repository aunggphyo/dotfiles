use super::*;
use base64::{Engine, engine::general_purpose};
use std::{
    collections::BTreeMap,
    ffi::{CStr, OsStr},
    io::Read,
    net::{IpAddr, Ipv4Addr, ToSocketAddrs},
    os::unix::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
};

pub struct Config {
    pub host: String,
    pub port: u16,
    pub method: String,
    pub password: String,
    pub expected: Option<Ipv4Addr>,
}

fn decode(value: &str) -> Result<String> {
    let bytes = general_purpose::STANDARD_NO_PAD
        .decode(
            value
                .trim_end_matches('=')
                .replace('-', "+")
                .replace('_', "/"),
        )
        .map_err(|_| "Invalid Outline key encoding.")?;
    String::from_utf8(bytes).map_err(|_| "Invalid Outline key encoding.".into())
}

fn host(value: &str) -> Result<String> {
    let value = value.trim_end_matches('.').to_ascii_lowercase();
    let bare = value
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(&value);
    if let Ok(ip) = bare.parse::<IpAddr>() {
        return Ok(ip.to_string());
    }
    ensure(
        value.len() <= 253
            && value.split('.').all(|s| {
                !s.is_empty()
                    && s.len() <= 63
                    && !s.starts_with('-')
                    && !s.ends_with('-')
                    && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            }),
        "Invalid endpoint hostname.",
    )?;
    Ok(value)
}

impl Config {
    pub fn load() -> Result<Self> {
        let uid = ["PKEXEC_UID", "SUDO_UID"]
            .iter()
            .find_map(|key| env::var(key).ok().filter(|v| !v.is_empty()))
            .ok_or("Cannot determine the invoking user.")?
            .parse::<u32>()?;
        let account = unsafe { libc::getpwuid(uid) };
        ensure(!account.is_null(), "Unknown invoking user.")?;
        let home = OsStr::from_bytes(unsafe { CStr::from_ptr((*account).pw_dir) }.to_bytes());
        let dir = File::options()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(home)?;
        ensure(
            dir.metadata()?.uid() == uid,
            "Invalid home directory owner.",
        )?;
        let mut file = File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(format!("/proc/self/fd/{}/.env.vpn", dir.as_raw_fd()))
            .map_err(|_| "Missing ~/.env.vpn or could not open it safely.")?;
        let st = file.metadata()?;
        ensure(
            st.is_file() && st.uid() == uid && st.mode() & 0o7777 == 0o600,
            "Require ~/.env.vpn owned by the invoking user with mode 600.",
        )?;
        let mut data = String::new();
        file.read_to_string(&mut data)?;
        Self::parse(&data)
    }

    fn parse(data: &str) -> Result<Self> {
        let mut vars = BTreeMap::new();
        for line in data
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with('#'))
        {
            let (k, v) = line.split_once('=').ok_or("Invalid .env.vpn assignment.")?;
            let v = v
                .strip_prefix('\'')
                .and_then(|s| s.strip_suffix('\''))
                .ok_or("Expected single-quoted value.")?;
            ensure(
                matches!(
                    k,
                    "OUTLINE_KEY" | "OUTLINE_SERVER_HOST" | "OUTLINE_EXPECTED_EXIT_IPV4"
                ) && !v.is_empty()
                    && !v.contains('\'')
                    && vars.insert(k, v).is_none(),
                "Invalid or duplicate .env.vpn assignment.",
            )?;
        }
        let key = vars
            .get("OUTLINE_KEY")
            .and_then(|k| k.strip_prefix("ss://"))
            .ok_or("Expected a static ss:// key.")?;
        ensure(
            !key.chars().any(char::is_whitespace),
            "Unexpected whitespace in key.",
        )?;
        let key = key.split('#').next().unwrap();
        let (authority, query) = key.split_once('?').unwrap_or((key, ""));
        for option in query.split('&').filter(|v| !v.is_empty()) {
            let (k, v) = option.split_once('=').unwrap_or((option, ""));
            let k = urlencoding::decode(k)?;
            let v = urlencoding::decode(v)?;
            ensure(
                k == "outline" || (k == "type" && v == "tcp"),
                "Unsupported Outline server option.",
            )?;
        }
        let legacy;
        let authority = if authority.contains('@') {
            authority
        } else {
            legacy = decode(authority)?;
            &legacy
        };
        let (user, server) = authority
            .rsplit_once('@')
            .ok_or("Invalid Outline endpoint.")?;
        let (hostname, port) = server
            .strip_suffix('/')
            .unwrap_or(server)
            .rsplit_once(':')
            .ok_or("Missing server port.")?;
        let hostname = host(hostname)?;
        ensure(
            hostname
                == host(
                    vars.get("OUTLINE_SERVER_HOST")
                        .ok_or("Missing OUTLINE_SERVER_HOST.")?,
                )?,
            "Key and OUTLINE_SERVER_HOST disagree.",
        )?;
        let port = port.parse::<u16>()?;
        ensure(port != 0, "Invalid server port.")?;
        let user = urlencoding::decode(user).map_err(|_| "Invalid Outline credentials.")?;
        let user = if user.contains(':') {
            user.into_owned()
        } else {
            decode(&user)?
        };
        let (method, password) = user.split_once(':').ok_or("Invalid Outline credentials.")?;
        ensure(
            matches!(
                method,
                "aes-128-gcm" | "aes-256-gcm" | "chacha20-ietf-poly1305"
            ) && !password.is_empty(),
            "Unsupported Outline cipher or empty password.",
        )?;
        Ok(Self {
            host: hostname,
            port,
            method: method.into(),
            password: password.into(),
            expected: vars
                .get("OUTLINE_EXPECTED_EXIT_IPV4")
                .map(|v| v.parse())
                .transpose()?,
        })
    }

    pub fn candidates(&self) -> Result<Vec<IpAddr>> {
        let mut ips: Vec<_> = (self.host.as_str(), self.port)
            .to_socket_addrs()
            .map_err(|_| "Could not resolve Outline server.")?
            .filter(|s| !matches!(s, std::net::SocketAddr::V6(v) if v.scope_id()!=0))
            .map(|s| s.ip())
            .filter(|ip| {
                !ip.is_loopback()
                    && !ip.is_unspecified()
                    && !ip.is_multicast()
                    && !match ip {
                        IpAddr::V4(v) => v.is_link_local(),
                        IpAddr::V6(v) => v.is_unicast_link_local(),
                    }
            })
            .collect();
        ips.sort();
        ips.dedup();
        Ok(ips)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_key(key: &str) -> Result<Config> {
        Config::parse(&format!(
            "OUTLINE_KEY='{key}'\nOUTLINE_SERVER_HOST='[2001:db8::1]'"
        ))
    }

    #[test]
    fn static_keys_preserve_the_password_and_ipv6_endpoint() {
        let user = "aes-256-gcm:example:p@ss";
        let encoded = general_purpose::URL_SAFE_NO_PAD.encode(user);
        let legacy = general_purpose::STANDARD.encode(format!("{user}@[2001:db8::1]:443"));
        for key in [
            format!("ss://{encoded}@[2001:db8::1]:443/?outline=1&type=tcp#example"),
            format!("ss://{legacy}"),
            "ss://aes-256-gcm:example%3Ap%40ss@[2001:db8::1]:443".into(),
        ] {
            let config = parse_key(&key).unwrap();
            assert_eq!(config.host, "2001:db8::1");
            assert_eq!(config.port, 443);
            assert_eq!(config.password, "example:p@ss");
        }
    }

    #[test]
    fn rejects_unsupported_server_options_and_host_mismatch() {
        assert!(parse_key("ss://aes-256-gcm:x@[2001:db8::1]:443?plugin=x").is_err());
        assert!(parse_key("ss://aes-256-gcm:x@wrong.example:443").is_err());
    }
}
