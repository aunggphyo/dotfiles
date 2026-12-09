use super::*;
use ipnet::Ipv4Net;
use std::{
    net::{IpAddr, Ipv4Addr},
    os::unix::fs::FileTypeExt,
};

fn rows(value: &Value) -> Result<&Vec<Value>> {
    value
        .as_array()
        .ok_or_else(|| "Invalid iproute2 response.".into())
}
fn field(v: &Value, key: &str) -> String {
    v[key]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| v[key].to_string())
}
fn family(peer: IpAddr) -> &'static str {
    if peer.is_ipv4() { "-4" } else { "-6" }
}
fn subnet(dst: &str) -> Result<Ipv4Net> {
    if dst.contains('/') {
        Ok(dst.parse::<Ipv4Net>()?.trunc())
    } else {
        Ok(Ipv4Net::new(dst.parse()?, 32)?)
    }
}

fn routing_policy() -> Result<(Value, u64)> {
    let mut ipv4 = Value::Null;
    let mut rules = Vec::new();
    for af in ["-4", "-6"] {
        publish(
            &format!("main{}", &af[1..]),
            run("ip", &[af, "route", "show", "table", "main", "default"])?,
        )?;
        let routes = ip(&["-N", "-j", af, "route", "show", "table", "all"])?;
        ensure(
            rows(&routes)?.iter().all(|r| field(r, "table") != "51888"),
            "Routing table 51888 already in use.",
        )?;
        if af == "-4" {
            ipv4 = routes;
        }
        rules.extend(
            rows(&ip(&["-N", "-j", af, "rule", "show"])?)?
                .iter()
                .cloned(),
        );
    }
    let mut priority = 50;
    for rule in &rules {
        ensure(
            field(rule, "table") != "51888",
            "Routing table 51888 already in use by a policy rule.",
        )?;
        let p = rule["priority"]
            .as_u64()
            .ok_or("Invalid policy priority.")?;
        if p > 0
            && matches!(field(rule, "table").as_str(), "254" | "main")
            && rule.get("suppress_prefixlen").is_some()
        {
            priority = priority.min(p - 1);
        }
    }
    ensure(
        priority > 0
            && rules.iter().all(|r| {
                r["priority"].as_u64().is_some_and(|p| {
                    p > priority || p == 0 && matches!(field(r, "table").as_str(), "255" | "local")
                })
            }),
        "Existing routing policy takes precedence over the VPN.",
    )?;
    let tun = subnet("10.255.0.0/24")?;
    for r in rows(&ipv4)? {
        if let Some(dst) = r["dst"].as_str().filter(|s| *s != "default") {
            let net = subnet(dst)?;
            ensure(
                !(tun.contains(&net) || net.contains(&tun)),
                "Existing route overlaps 10.255.0.0/24.",
            )?;
        }
    }
    Ok((ipv4, priority))
}

fn uplink(candidates: Vec<IpAddr>) -> Result<(IpAddr, String, Value)> {
    for peer in candidates {
        let Ok(path) = ip(&["-j", family(peer), "route", "get", &peer.to_string()]) else {
            continue;
        };
        let Some(dev) = path[0]["dev"].as_str() else {
            continue;
        };
        if dev.is_empty()
            || dev == "lo"
            || !dev
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
            || Path::new(&format!("/sys/class/net/{dev}/tun_flags")).exists()
        {
            continue;
        }
        let link = ip(&["-j", "-d", "link", "show", "dev", dev])?;
        if matches!(
            link[0]["linkinfo"]["info_kind"].as_str(),
            None | Some("bridge" | "bond" | "vlan" | "team" | "veth")
        ) {
            return Ok((peer, dev.into(), path[0].clone()));
        }
    }
    Err("No reachable uplink for the Outline endpoint.".into())
}

fn uplink_routes(af: &str, dev: &str) -> Result<Vec<String>> {
    let routes = ip(&["-N", "-j", af, "route", "show", "table", "main"])?;
    let mut snapshot = Vec::new();
    for r in rows(&routes)?
        .iter()
        .filter(|r| r["dev"] == dev || r["dst"] == "default")
    {
        let mut row = json!({});
        for k in [
            "dst", "dev", "gateway", "metric", "nexthops", "prefsrc", "pref",
        ] {
            row[k] = r[k].clone();
        }
        row.sort_all_objects();
        snapshot.push(row.to_string());
    }
    snapshot.sort();
    Ok(snapshot)
}
fn nameservers(conf: &str) -> Vec<&str> {
    conf.lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            (f.next() == Some("nameserver")).then(|| f.next()).flatten()
        })
        .collect()
}

fn lan_routes(routes: &Value, dev: &str) -> Result<Vec<Ipv4Net>> {
    let private = [
        subnet("10.0.0.0/8")?,
        subnet("172.16.0.0/12")?,
        subnet("192.168.0.0/16")?,
    ];
    let mut lan = Vec::new();
    for r in rows(routes)? {
        if matches!(field(r, "table").as_str(), "null" | "main" | "254")
            && r["dev"] == dev
            && matches!(field(r, "scope").as_str(), "link" | "253")
        {
            let net = subnet(r["dst"].as_str().ok_or("Invalid link route.")?)?;
            if private.iter().any(|p| p.contains(&net)) {
                lan.push(net);
            }
        }
    }
    lan.sort();
    lan.dedup();
    Ok(lan)
}
fn tunnel_https(request: &[&str]) -> Result<String> {
    let mut args = vec![
        "-q",
        "-4fsS",
        "--proxy",
        "",
        "--interface",
        "tun0",
        "--max-time",
        "8",
        "--resolve",
        "one.one.one.one:443:1.1.1.1",
    ];
    args.extend_from_slice(request);
    run("curl", &args).map_err(|_| "HTTPS probe through tun0 failed.".into())
}
fn probe() -> Result<Ipv4Addr> {
    let response = tunnel_https(&["https://one.one.one.one/cdn-cgi/trace"])?;
    Ok(response
        .lines()
        .find_map(|l| l.strip_prefix("ip="))
        .ok_or("HTTPS probe returned no address.")?
        .parse()?)
}

struct Journal(usize);
impl Journal {
    fn add(&mut self, af: &str, kind: &str, selectors: &[&str]) -> Result<()> {
        self.0 += 1;
        let record = format!("op.{:03}", self.0);
        let mut args = vec![af, kind, "del"];
        args.extend_from_slice(selectors);
        publish(&record, format!("{}\0", args.join("\0")))?;
        args[2] = "add";
        // A rejected add owns nothing. An interrupted command has uncertain
        // status, so retain its record for rollback.
        let out = command("ip").args(args).output()?;
        if !out.status.success() {
            if out.status.code().is_some() {
                fs::remove_file(state(&record))?;
            }
            return Err(format!(
                "ip {kind} add failed: {}",
                String::from_utf8_lossy(&out.stderr)
            )
            .into());
        }
        Ok(())
    }
}

fn install_routes(
    peer: IpAddr,
    dev: &str,
    path: &Value,
    lan: &[Ipv4Net],
    priority: u64,
) -> Result<()> {
    let mut journal = Journal(0);
    let addr = peer.to_string();
    let mut route = vec![addr.as_str()];
    if let Some(gw) = path["gateway"].as_str() {
        route.extend(["via", gw, "dev", dev, "onlink"]);
    } else {
        route.extend(["dev", dev]);
    }
    if let Some(src) = path["prefsrc"].as_str() {
        route.extend(["src", src]);
    }
    route.extend(["proto", "242", "table", "51888"]);
    journal.add(family(peer), "route", &route)?;
    for net in lan {
        if net.prefix_len() == 32 && IpAddr::V4(net.addr()) == peer {
            continue;
        }
        journal.add(
            "-4",
            "route",
            &[
                &net.to_string(),
                "dev",
                dev,
                "scope",
                "link",
                "proto",
                "242",
                "table",
                "51888",
            ],
        )?;
    }
    journal.add(
        "-4",
        "route",
        &["default", "dev", "tun0", "proto", "242", "table", "51888"],
    )?;
    let p = priority.to_string();
    journal.add(
        "-4",
        "rule",
        &["pref", &p, "lookup", "51888", "protocol", "242"],
    )?;
    if peer.is_ipv6() {
        journal.add(
            "-6",
            "rule",
            &[
                "pref", &p, "to", &addr, "lookup", "51888", "protocol", "242",
            ],
        )?;
    }
    Ok(())
}

pub fn connect(cancelled: &AtomicBool) -> Result<Ipv4Addr> {
    let active = || ensure(!cancelled.load(Ordering::SeqCst), "Startup cancelled.");
    active()?;
    ensure(
        fs::metadata("/dev/net/tun")?.file_type().is_char_device(),
        "Missing /dev/net/tun.",
    )?;
    let help = run("sslocal", &["--help"])?;
    ensure(
        [
            "--tun-interface-name",
            "--tun-interface-address",
            "--outbound-fwmark",
            "--protocol",
            "tun]",
        ]
        .iter()
        .all(|s| help.contains(s)),
        "Install sslocal with TUN support.",
    )?;
    ensure(
        !Path::new("/sys/class/net/tun0").try_exists()?,
        "tun0 is already in use.",
    )?;
    ensure(
        !session::firewall_exists()?,
        "Firewall table already in use.",
    )?;
    let token = fs::read_to_string("/proc/sys/kernel/random/uuid")?;
    let token = token.trim();
    publish("token", token)?;
    let (routes, priority) = routing_policy()?;
    let resolved = run("resolvectl", &["status"]).is_ok();
    let conf = fs::read_to_string("/etc/resolv.conf")?;
    publish("resolv.conf", &conf)?;
    let cfg = config::Config::load()?;
    let (peer, dev, path) = uplink(cfg.candidates()?)?;
    let af = family(peer);
    publish("uplink", format!("{af} {dev}"))?;
    publish(
        "uplink-routes",
        serde_json::to_vec(&uplink_routes(af, &dev)?)?,
    )?;
    let lan = lan_routes(&routes, &dev)?;
    let servers = nameservers(&conf);
    ensure(!servers.is_empty(), "No system nameservers in resolv.conf.")?;
    let mut dns = Vec::new();
    for ns in &servers {
        if let Ok(addr) = ns.parse::<Ipv4Addr>()
            && lan.iter().any(|n| n.contains(&addr))
        {
            dns.push(addr.to_string());
        }
    }
    dns.sort();
    dns.dedup();
    publish("lan-dns", dns.join("\n"))?;
    active()?;
    publish(
        "config.json",
        serde_json::to_vec(
            &json!({"server":peer,"server_port":cfg.port,"method":cfg.method,"password":cfg.password,"mode":"tcp_and_udp"}),
        )?,
    )?;
    session::spawn("client", token)?;
    for _ in 0..100 {
        active()?;
        if session::attached().unwrap_or(false) {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    ensure(
        session::attached().unwrap_or(false),
        "sslocal did not attach to tun0.",
    )?;
    let index = fs::read_to_string("/sys/class/net/tun0/ifindex")?
        .trim()
        .parse::<u32>()?;
    publish("ifindex", index.to_string())?;
    fs::remove_file(state("config.json"))?;
    active()?;
    firewall::install(token, index, &dev, peer, cfg.port, &lan, &dns)?;
    install_routes(peer, &dev, &path, &lan, priority)?;
    active()?;
    if resolved {
        run("resolvectl", &["dns", "tun0", "1.1.1.1", "1.0.0.1"])?;
        run("resolvectl", &["domain", "tun0", "~."])?;
        run("resolvectl", &["default-route", "tun0", "yes"])?;
    }
    for ns in servers {
        if resolved && matches!(ns, "127.0.0.53" | "127.0.0.54") {
            continue;
        }
        let target = if dns.iter().any(|s| s == ns) {
            "1.1.1.1"
        } else {
            ns
        };
        ensure(
            ip(&["-j", "-4", "route", "get", target])?[0]["dev"] == "tun0",
            "System DNS server is outside the tunnel.",
        )?;
    }
    ensure(
        ip(&["-j", af, "route", "get", &peer.to_string(), "mark", "51888"])?[0]["dev"] == dev,
        "Endpoint route no longer selects the uplink.",
    )?;
    let exit = probe()?;
    ensure(
        cfg.expected.is_none_or(|expected| expected == exit),
        "Observed exit IPv4 differs from OUTLINE_EXPECTED_EXIT_IPV4.",
    )?;
    active()?;
    if resolved {
        run(
            "timeout",
            &[
                "10",
                "resolvectl",
                "query",
                "--cache=no",
                "--protocol=dns",
                "-4",
                "example.org",
            ],
        )
        .map_err(|_| "Fresh DNS lookup failed.")?;
    }
    run("timeout", &["10", "getent", "ahostsv4", "example.org"])
        .map_err(|_| "System DNS lookup failed.")?;
    active()?;
    session::spawn("watch", token)?;
    for _ in 0..100 {
        active()?;
        if state("monitor-ready").try_exists()? {
            return Ok(exit);
        }
        thread::sleep(Duration::from_millis(50));
    }
    Err("Tunnel monitor failed to start.".into())
}

fn health(af: &str, dev: &str, failures: &mut usize) -> Result<()> {
    let expected: Vec<String> = serde_json::from_str(&read("uplink-routes")?)?;
    ensure(
        uplink_routes(af, dev)? == expected,
        "Uplink routes changed.",
    )?;
    if !read("lan-dns")?.is_empty() {
        ensure(
            nameservers(&fs::read_to_string("/etc/resolv.conf")?)
                == nameservers(&read("resolv.conf")?),
            "System nameservers changed.",
        )?;
    }
    ensure(session::attached()?, "Tunnel detached.")?;
    *failures = if tunnel_https(&[
        "--head",
        "--output",
        "/dev/null",
        "https://one.one.one.one/",
    ])
    .is_ok()
    {
        0
    } else {
        *failures + 1
    };
    ensure(*failures < 3, "Tunnel health check failed.")
}
pub fn watch(token: &str) -> Result<()> {
    session::await_owner("watcher", token)?;
    let uplink = read("uplink")?;
    let (af, dev) = uplink.split_once(' ').ok_or("Invalid uplink state.")?;
    fs::write(state("monitor-ready"), "")?;
    let mut failures = 0;
    loop {
        thread::sleep(Duration::from_secs(10));
        let _lock = lock()?;
        if read("token").ok().as_deref() != Some(token) {
            return Ok(());
        }
        if let Err(e) = health(af, dev, &mut failures) {
            let _ = run(
                "logger",
                &["-t", "outline-vpn", &format!("{e} Disconnecting.")],
            );
            return session::restore();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_direct_private_routes_on_the_selected_uplink_bypass_tun() {
        let routes = json!([
            {"dst":"192.168.10.0/24","dev":"eth0","scope":253,"table":254},
            {"dst":"172.16.0.1","dev":"eth0","scope":"link"},
            {"dst":"192.168.11.0/24","dev":"eth1","scope":"link"},
            {"dst":"192.168.12.0/24","dev":"eth0","scope":"link","table":100},
            {"dst":"10.0.0.0/7","dev":"eth0","scope":"link"},
            {"dst":"10.20.0.0/16","dev":"eth0","gateway":"192.168.10.1"}
        ]);
        assert_eq!(
            lan_routes(&routes, "eth0").unwrap(),
            [
                subnet("172.16.0.1/32").unwrap(),
                subnet("192.168.10.0/24").unwrap()
            ]
        );
    }
}
