use super::*;
use ipnet::Ipv4Net;
use std::fmt::Write as _;
use std::net::IpAddr;

pub fn install(
    token: &str,
    index: u32,
    dev: &str,
    peer: IpAddr,
    port: u16,
    lan: &[Ipv4Net],
    dns: &[String],
) -> Result<()> {
    let zone = 1 + u32::from_str_radix(&token[..4], 16)? % 65535;
    let mark = 51888;
    let transport = if peer.is_ipv4() { "ip" } else { "ip6" };
    let dns_accept = if dns.is_empty() {
        String::new()
    } else {
        format!(
            "        ct zone {zone} ct status dnat ip daddr 1.1.1.1 meta l4proto {{ tcp, udp }} th dport 53 accept\n"
        )
    };
    let mut lan_rules = String::new();
    for subnet in lan {
        writeln!(
            lan_rules,
            r#"        oifname "{dev}" ip daddr {subnet} accept"#
        )?;
    }
    let mut rules = format!(
        r#"create table inet outline_vpn {{ comment "{token}"; }}
table inet outline_vpn {{
    chain output {{
        type filter hook output priority 100; policy drop;
        oifname "lo" accept
        meta oif {index} accept
        oifname "{dev}" meta mark {mark} {transport} daddr {peer} meta l4proto {{ tcp, udp }} th dport {port} accept
        meta nfproto ipv4 udp sport 68 udp dport 67 accept
        meta nfproto ipv6 udp sport 546 udp dport 547 accept
        ip6 hoplimit 255 icmpv6 type {{ nd-router-solicit, nd-neighbor-solicit, nd-neighbor-advert }} accept
{dns_accept}        meta l4proto {{ tcp, udp }} th dport {{ 53, 853, 5353, 5355 }} drop
{lan_rules}    }}
    chain forward {{
        type filter hook forward priority 100; policy drop;
        meta oif {index} accept
        meta iif {index} ct state established,related accept
    }}
}}
"#
    );
    if !dns.is_empty() {
        let lan_dns = dns.join(",");
        rules.push_str(&format!(r#"table inet outline_vpn {{
    chain dns_output_zone {{
        type filter hook output priority raw; policy accept;
        meta mark != {mark} ip daddr {{ {lan_dns}, 1.1.1.1 }} meta l4proto {{ tcp, udp }} th dport 53 ct zone set {zone}
    }}
    chain dns_reply_zone {{
        type filter hook prerouting priority raw; policy accept;
        meta iif {index} ip saddr 1.1.1.1 meta l4proto {{ tcp, udp }} th sport 53 ct zone set {zone}
    }}
    chain dns_egress {{
        type filter hook postrouting priority 100; policy accept;
        ct zone {zone} ct status dnat ip daddr 1.1.1.1 meta oif != {index} drop
    }}
    chain dns_redirect {{
        type nat hook output priority dstnat; policy accept;
        ct zone {zone} ip daddr {{ {lan_dns} }} meta l4proto {{ tcp, udp }} th dport 53 dnat ip to 1.1.1.1
    }}
}}
"#));
    }
    fs::write(state("firewall.nft"), rules)?;
    let file = "/run/outline-vpn/firewall.nft";
    run("nft", &["-c", "-f", file])?;
    publish("firewall", "")?;
    run("nft", &["-f", file])?;
    Ok(())
}
