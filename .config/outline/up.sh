#!/usr/bin/bash
set -Eeuo pipefail
set +x
ulimit -c 0
export PATH=/usr/local/sbin:/usr/local/bin:/usr/bin LC_ALL=C
here=$(dirname -- "$(realpath -- "${BASH_SOURCE[0]}")")
# shellcheck source=down.sh
source "$here/down.sh"

# Decode only static SIP002/legacy Outline keys. Never source the env file
# as shell code or pass its contents to an external program on argv.
prepare_config() {
    python3 - "$state" <<'PY'
import base64, ipaddress, json, os, pathlib, pwd, re, socket, sys, urllib.parse as url
from stat import S_IMODE, S_ISREG
state = pathlib.Path(sys.argv[1])
uid = int(os.environ.get("PKEXEC_UID") or os.environ.get("SUDO_UID") or "-1")
def check(ok, message):
    if not ok:
        sys.exit(message)
try:
    account = pwd.getpwuid(uid)
except (KeyError, ValueError):
    sys.exit("Cannot determine the desktop user's home directory.")
folder = pathlib.Path(account.pw_dir)
path = folder / ".env.vpn"
def decode(value):
    return base64.b64decode(value + "=" * (-len(value) % 4), altchars=b"-_", validate=True).decode()
def host(value):
    value = value.removeprefix("[").removesuffix("]").lower().rstrip(".")
    try:
        return str(ipaddress.ip_address(value))
    except ValueError:
        check(len(value) <= 253 and all(re.fullmatch(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?", label)
              for label in value.split(".")), "Invalid endpoint hostname.")
        return value
try:
    st = folder.lstat()
    check(folder.is_dir() and not folder.is_symlink() and st.st_uid == uid,
          "Require the credential file in the invoking user's home directory.")
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)) as f:
        st = os.fstat(f.fileno())
        check(S_ISREG(st.st_mode) and st.st_uid == uid and S_IMODE(st.st_mode) == 0o600,
              "Require ~/.env.vpn owned by the invoking user with mode 600.")
        values = {}
        for line in f:
            line = line.strip()
            if not line or line.startswith("#"):
                continue
            match = re.fullmatch(r"(OUTLINE_KEY|OUTLINE_SERVER_HOST|OUTLINE_EXPECTED_EXIT_IPV4)='([^']+)'", line)
            check(match and match[1] not in values, "Invalid or duplicate .env.vpn assignment.")
            values[match[1]] = match[2]
    if "OUTLINE_EXPECTED_EXIT_IPV4" in values:
        (state/"expected").write_text(str(ipaddress.IPv4Address(values["OUTLINE_EXPECTED_EXIT_IPV4"])))
    key = values["OUTLINE_KEY"]
    check(key.startswith("ss://") and not any(c.isspace() for c in key), "Expected a static ss:// key.")
    parsed = url.urlsplit(key)
    if "@" not in parsed.netloc:
        legacy = key[5:].split("#")[0].split("?")[0]
        parsed = url.urlsplit("ss://" + decode(legacy) + ("?" + parsed.query if parsed.query else ""))
    check(parsed.path in ("", "/") and all(k == "outline" or (k, v) == ("type", "tcp")
          for k, v in url.parse_qsl(parsed.query, keep_blank_values=True)),
          "Unsupported server options. Plugins and Outline prefixes require separate client support.")
    endpoint = host(parsed.hostname)
    check(endpoint == host(values["OUTLINE_SERVER_HOST"]), "Key and OUTLINE_SERVER_HOST disagree.")
    port = parsed.port
    check(port and 0 < port <= 65535, "Invalid server port.")
    userinfo = url.unquote(parsed.netloc.rsplit("@", 1)[0], errors="strict")
    method, password = (userinfo if ":" in userinfo else decode(userinfo)).split(":", 1)
    check(method in {"aes-128-gcm","aes-256-gcm","chacha20-ietf-poly1305"} and password,
          "Expected a supported Outline AEAD cipher and nonempty password.")
    ips = []
    for af, _, _, _, addr in socket.getaddrinfo(endpoint, port, type=socket.SOCK_STREAM):
        ip = ipaddress.ip_address(addr[0])
        if not (ip.is_unspecified or ip.is_loopback or ip.is_multicast or ip.is_link_local or "%" in str(ip)):
            ips.append(ip)
    check(ips, "No usable endpoint address.")
    (state/"candidates").write_text("".join(f"{ip}\n" for ip in sorted(set(ips),key=lambda i:(i.version,int(i)))))
    (state/"port").write_text(str(port))
    (state/"config.json").write_text(json.dumps(dict(server_port=port, method=method, password=password, mode="tcp_and_udp")))
except FileNotFoundError:
    sys.exit("Missing ~/.env.vpn in the invoking user’s home directory.")
except KeyError:
    sys.exit("Both OUTLINE_KEY and OUTLINE_SERVER_HOST are required in ~/.env.vpn.")
except socket.gaierror:
    sys.exit("Could not resolve the Outline server before connecting. Check the hostname and uplink DNS.")
except (ValueError, AttributeError):
    sys.exit("Invalid Outline key encoding, address or port. Check the private configuration.")
except OSError:
    sys.exit("Could not access the private configuration or write session state.")
PY
}

seqno=0
add_ip() {
    local family=$1 kind=$2 file
    shift 2
    printf -v file '%s/op.%03d' "$state" "$((++seqno))"
    printf '%s\0' "-$family" "$kind" del "$@" > "$state/pending"
    mv "$state/pending" "$file"
    if ! ip "-$family" "$kind" add "$@"; then
        rm -- "$file"
        return 1
    fi
}

attached() {
    local pid start
    read -r pid start < "$state/client" &&
        [[ $(awk '{print $22}' "/proc/$pid/stat" 2>/dev/null) == "$start" ]] &&
        grep -qsE '^iff:[[:space:]]+tun0$' /proc/"$pid"/fdinfo/* &&
        ip -j -4 addr show dev tun0 | jq -e 'any(.[].addr_info[]; .local=="10.255.0.1" and .prefixlen==24)' >/dev/null
}
probe() {
    curl -q -4fsS --proxy '' --interface tun0 --max-time 8 \
        --resolve one.one.one.one:443:1.1.1.1 https://one.one.one.one/cdn-cgi/trace |
        awk -F= '$1=="ip" && $2 ~ /^[0-9.]+$/ {print $2; ok=1} END {exit !ok}'
}
# Exclude RA/DHCP lifetimes and use the live main table without our overlay.
uplink_routes() {
    ip -N -j "-$1" route show table main | jq -cS --arg dev "$2" \
        '[.[] | select(.dev==$dev or .dst=="default") | {dst,dev,gateway,metric,nexthops,prefsrc,pref}] | sort'
}
watch_session() {
    local token=$1 failures=0 family dev live reason="Tunnel health check failed."
    [[ -r $state/token && $(<"$state/token") == "$token" ]] || exit 1
    awk '{print $1, $22}' "/proc/$$/stat" > "$state/watch.tmp"
    mv "$state/watch.tmp" "$state/watcher"
    while sleep 10; do
        lock_network
        [[ -r $state/token && $(<"$state/token") == "$token" ]] || exit 0
        read -r family dev < "$state/uplink"
        live=$(uplink_routes "$family" "$dev") || break
        if [[ $live != "$(<"$state/uplink-routes")" ]]; then
            reason="Uplink routes changed."
            break
        fi
        if [[ -s $state/lan-dns ]] && ! cmp -s \
            <(awk '$1=="nameserver" {print $2}' /etc/resolv.conf) \
            <(awk '$1=="nameserver" {print $2}' "$state/resolv.conf"); then
            reason="System nameservers changed."
            break
        fi
        if ! attached; then break; fi
        if probe >/dev/null 2>&1; then failures=0; else ((++failures)); fi
        (( failures < 3 )) || break
        exec 9>&-
    done
    logger -t outline-vpn "$reason Disconnecting and restoring ordinary networking." || true
    restore
}

require flock ip nft jq python3 curl grep awk
if [[ ${1-} == --watch && $# == 2 ]]; then watch_session "$2"; exit; fi
controlled=0
if [[ $# == 1 && $1 == --controlled ]]; then
    controlled=1
    printf 'AUTHORIZED\n'
    IFS= read -r request && [[ $request == START ]] || exit 1
elif (( $# )); then
    die "Usage: sudo up.sh"
fi
require setsid logger getent timeout cmp paste
command -v sslocal >/dev/null || die 'sslocal is missing from the system PATH. For an existing Cargo installation, run this from your normal shell:
  sudo install -o root -g root -m 0755 "$HOME/.cargo/bin/sslocal" /usr/local/bin/sslocal'
lock_network
[[ ! -e $state ]] || die "Session state exists. Run down.sh before reconnecting."
[[ -c /dev/net/tun ]] || die "Missing /dev/net/tun."
help=$(sslocal --help)
for flag in --tun-interface-name --tun-interface-address --outbound-fwmark --server-url; do
    [[ $help == *"$flag"* ]] || die "Installed sslocal lacks $flag."
done
[[ $help == *'--protocol'* && $help == *'tun]'* ]] || die "Install sslocal with local-tun support."
[[ ! -e /sys/class/net/tun0 ]] || die "tun0 is already in use."
tables=$(nft -j list tables)
jq -e 'all(.nftables[].table?; .name!="outline_vpn" or .family!="inet")' <<<"$tables" >/dev/null ||
    die "Firewall table inet outline_vpn already exists."
mkdir -m 700 "$state"
rollback() {
    local status=$?
    trap - EXIT
    trap '' HUP INT TERM
    restore || log "Rollback incomplete. Run down.sh to retry."
    exit "$status"
}
trap rollback EXIT
trap 'exit 130' INT
trap 'exit 143' TERM HUP
if (( controlled )); then
    # EOF includes a crashed desktop worker. TERM runs this same shell's
    # rollback under its existing lock. A pidfd pins the intended parent.
    exec 3<&0
    python3 -c '
import os, select, signal, sys
parent = os.pidfd_open(int(sys.argv[1]))
ready, _, _ = select.select([0, parent], [], [])
if parent not in ready and sys.stdin.readline() != "COMMIT\n":
    signal.pidfd_send_signal(parent, signal.SIGTERM)
    sys.exit(1)
' "$$" <&3 3<&- 9>&- &
    controller=$!
    exec 3<&-
fi
cat /proc/sys/kernel/random/uuid > "$state/token"
for family in 4 6; do
    ip -"$family" route show table main default > "$state/main$family"
    ip -N -j -"$family" route show table all > "$state/routes$family"
    ip -N -j -"$family" rule show > "$state/rules$family"
    jq -e --argjson t "$table" 'all(.[]; .table!=$t and .table!=($t|tostring))' "$state/routes$family" >/dev/null ||
        die "Routing table $table already in use."
    jq -e --argjson t "$table" 'all(.[]; (.table|tostring)!=($t|tostring))' "$state/rules$family" >/dev/null ||
        die "An IPv$family policy rule already references table $table."
done
# A main-table lookup that suppresses the default route is common on
# multihomed hosts. Place the VPN before it, retaining the local rule first.
priority=$(jq -s '[.[][] | select(.priority>0 and (.table|tostring)=="254" and has("suppress_prefixlen"))
                  | .priority-1] + [50] | min' "$state/rules4" "$state/rules6")
(( priority > 0 )) || die "No free rule priority between local delivery and the main-table policy."
for family in 4 6; do
    conflicts=$(jq -c --argjson p "$priority" '.[] | select(.priority <= $p)
        | select((.priority==0 and ((.table|tostring)=="255" or .table=="local")) | not)' "$state/rules$family")
    [[ -z $conflicts ]] || die "IPv$family policy would take precedence over the VPN: $conflicts"
done
ip -j addr show > "$state/addresses"
python3 - "$state/routes4" <<'PY'
import ipaddress as ip, json, sys
net = ip.ip_network("10.255.0.0/24")
for r in json.load(open(sys.argv[1])):
    dest = r.get("dst", "default")
    if dest != "default" and ip.ip_network(dest, strict=False).overlaps(net):
        sys.exit("Existing route overlaps 10.255.0.0/24.")
PY
resolved=0
if command -v resolvectl >/dev/null && resolvectl status > "$state/dns" 2>/dev/null; then resolved=1; fi
cp -L /etc/resolv.conf "$state/resolv.conf"
prepare_config
path=
while read -r peer; do
    family=4; [[ $peer != *:* ]] || family=6
    path=$(ip -j "-$family" route get "$peer" 2>/dev/null) || continue
    dev=$(jq -er '.[0].dev' <<<"$path") || continue
    [[ $dev =~ ^[a-zA-Z0-9_.-]+$ && $dev != lo && ! -e /sys/class/net/$dev/tun_flags ]] || continue
    kind=$(ip -j -d link show dev "$dev" | jq -r '.[0].linkinfo.info_kind // "physical"')
    case $kind in physical|bridge|bond|vlan|team|veth) break ;; esac
done < "$state/candidates"
[[ -n ${peer:-} && -n $path ]] || die "No reachable uplink for the Outline endpoint."
printf '%s %s\n' "$family" "$dev" > "$state/uplink"
uplink_routes "$family" "$dev" > "$state/uplink-routes"
gateway=$(jq -r '.[0].gateway // empty' <<<"$path")
port=$(<"$state/port")
jq --arg ip "$peer" '.server=$ip' "$state/config.json" > "$state/pending"
mv "$state/pending" "$state/config.json"

# Publish process identity before exec so interrupted startup is recoverable.
(
    exec 9>&-
    # Wait for the parent to publish ownership before doing anything persistent.
    for ((attempt=0; attempt<100; attempt++)); do
        [[ -s $state/client && $(<"$state/client") == "$BASHPID "* ]] && break
        sleep .05
    done
    [[ -s $state/client && $(<"$state/client") == "$BASHPID "* ]] || exit 1
    exec setsid sslocal -c "$state/config.json" -U --protocol tun --tun-interface-name tun0 \
        --tun-interface-address 10.255.0.1/24 --outbound-fwmark "$mark"
) </dev/null >/dev/null 2>&1 &
child=$!
awk '{print $1, $22}' "/proc/$child/stat" > "$state/pid.tmp"
mv "$state/pid.tmp" "$state/client"
for ((i=0; i<100; i++)); do
    [[ ! -s $state/client ]] || { attached && break; }
    kill -0 "$child" 2>/dev/null || die "sslocal exited during TUN setup."
    sleep .05
done
attached || die "sslocal did not attach to the requested TUN address."
cat /sys/class/net/tun0/ifindex > "$state/ifindex"
rm -- "$state/config.json"

# Only directly attached RFC1918 subnets on the selected uplink bypass TUN.
python3 - "$state/routes4" "$dev" > "$state/lan" <<'PY'
import ipaddress as ip, json, sys
private = [ip.ip_network(s) for s in ("10.0.0.0/8","172.16.0.0/12","192.168.0.0/16")]
for r in json.load(open(sys.argv[1])):
    if r.get("table",254) not in (254,"254","main") or r.get("dev")!=sys.argv[2] or r.get("scope") not in ("link",253,"253"):
        continue
    net = ip.ip_network(r["dst"],strict=False)
    if any(net.subnet_of(p) for p in private):
        print(net)
PY
# Only redirect port 53 on configured IPv4 LAN resolvers. A query to a
# local stub must still reach that stub. DHCP continues to own resolv.conf.
python3 - "$state" <<'PYDNS'
import ipaddress, pathlib, sys
state = pathlib.Path(sys.argv[1])
lan = [ipaddress.ip_network(net) for net in (state/"lan").read_text().split()]
servers = set()
for line in (state/"resolv.conf").read_text().splitlines():
    fields = line.split()
    if len(fields) >= 2 and fields[0] == "nameserver":
        address = ipaddress.ip_address(fields[1])
        if any(address in net for net in lan):
            servers.add(str(address))
(state/"lan-dns").write_text("".join(ip+"\n" for ip in sorted(servers)))
PYDNS
transport=ip; [[ $family == 4 ]] || transport=ip6
token=$(<"$state/token")
cat > "$state/firewall.nft" <<EOF
create table inet outline_vpn { comment "$token"; }
table inet outline_vpn {
    chain output {
        type filter hook output priority 100; policy drop;
        oifname "lo" accept
        meta oif $(<"$state/ifindex") accept
        oifname "$dev" meta mark $mark $transport daddr $peer meta l4proto { tcp, udp } th dport $port accept
        meta nfproto ipv4 udp sport 68 udp dport 67 accept
        meta nfproto ipv6 udp sport 546 udp dport 547 accept
        ip6 hoplimit 255 icmpv6 type { nd-router-solicit, nd-neighbor-solicit, nd-neighbor-advert } accept
EOF
if [[ -s $state/lan-dns ]]; then
    zone=$(( 1 + 16#${token:0:4} % 65535 ))
    # LOCAL_OUT retains the original output device in its hook context
    # across DNAT. Verify the final device in POSTROUTING below.
    echo "        ct zone $zone ct status dnat ip daddr 1.1.1.1 meta l4proto { tcp, udp } th dport 53 accept" >> "$state/firewall.nft"
fi
cat >> "$state/firewall.nft" <<EOF
        meta l4proto { tcp, udp } th dport { 53, 853, 5353, 5355 } drop
EOF
while read -r subnet; do
    printf '        oifname "%s" ip daddr %s accept\n' "$dev" "$subnet" >> "$state/firewall.nft"
done < "$state/lan"
cat >> "$state/firewall.nft" <<EOF
    }
    chain forward {
        type filter hook forward priority 100; policy drop;
        meta oif $(<"$state/ifindex") accept
        meta iif $(<"$state/ifindex") ct state established,related accept
    }
}
EOF
if [[ -s $state/lan-dns ]]; then
    lan_dns=$(paste -sd, "$state/lan-dns")
    # A separate conntrack zone keeps pre-VPN DNS sockets out of this NAT
    # mapping and stops reusing the mapping as soon as this table is removed.
    cat >> "$state/firewall.nft" <<EOF
table inet outline_vpn {
    chain dns_output_zone {
        type filter hook output priority raw; policy accept;
        meta mark != $mark ip daddr { $lan_dns, 1.1.1.1 } meta l4proto { tcp, udp } th dport 53 ct zone set $zone
    }
    chain dns_reply_zone {
        type filter hook prerouting priority raw; policy accept;
        meta iif $(<"$state/ifindex") ip saddr 1.1.1.1 meta l4proto { tcp, udp } th sport 53 ct zone set $zone
    }
    chain dns_egress {
        type filter hook postrouting priority 100; policy accept;
        ct zone $zone ct status dnat ip daddr 1.1.1.1 meta oif != $(<"$state/ifindex") drop
    }
    chain dns_redirect {
        type nat hook output priority dstnat; policy accept;
        ct zone $zone ip daddr { $lan_dns } meta l4proto { tcp, udp } th dport 53 dnat ip to 1.1.1.1
    }
}
EOF
fi
nft -c -f "$state/firewall.nft"
touch "$state/firewall"
nft -f "$state/firewall.nft"

nexthop=(dev "$dev")
[[ -z $gateway ]] || nexthop=(via "$gateway" dev "$dev" onlink)
source_ip=$(jq -r '.[0].prefsrc // empty' <<<"$path")
[[ -z $source_ip ]] || nexthop+=(src "$source_ip")
add_ip "$family" route "$peer" "${nexthop[@]}" proto "$proto" table "$table"
while read -r subnet; do
    [[ $subnet != "$peer/32" ]] || continue
    add_ip 4 route "$subnet" dev "$dev" scope link proto "$proto" table "$table"
done < "$state/lan"
add_ip 4 route default dev tun0 proto "$proto" table "$table"
add_ip 4 rule pref "$priority" lookup "$table" protocol "$proto"
if [[ $family == 6 ]]; then
    add_ip 6 rule pref "$priority" to "$peer" lookup "$table" protocol "$proto"
fi
if (( resolved )); then
    resolvectl dns tun0 1.1.1.1 1.0.0.1
    resolvectl domain tun0 '~.'
    resolvectl default-route tun0 yes
fi
mapfile -t nameservers < <(awk '$1=="nameserver" {print $2}' "$state/resolv.conf")
(( ${#nameservers[@]} )) || die "No system nameservers in resolv.conf."
for ns in "${nameservers[@]}"; do
    if (( resolved )) && [[ $ns == 127.0.0.53 || $ns == 127.0.0.54 ]]; then continue; fi
    if grep -Fxq -- "$ns" "$state/lan-dns"; then ns=1.1.1.1; fi
    dns_dev=$(ip -j -4 route get "$ns" | jq -er '.[0].dev')
    [[ $dns_dev == tun0 ]] || die "System DNS server is outside the tunnel. Use the resolved stub or a tunneled IPv4 resolver."
done
egress=$(ip -j "-$family" route get "$peer" mark "$mark" | jq -er '.[0].dev')
[[ $egress == "$dev" ]] || die "Endpoint route no longer selects the uplink."
exit_ip=$(probe) || die "HTTPS probe through tun0 failed."
if [[ -s $state/expected && $(<"$state/expected") != "$exit_ip" ]]; then
    die "Observed exit IPv4 $exit_ip differs from OUTLINE_EXPECTED_EXIT_IPV4."
fi
if (( resolved )); then
    timeout 10 resolvectl query --cache=no --protocol=dns -4 example.org >/dev/null ||
        die "Fresh DNS lookup through systemd-resolved failed."
fi
timeout 10 getent ahostsv4 example.org >/dev/null || die "System DNS lookup failed."
setsid "$here/up.sh" --watch "$token" 9>&- </dev/null >/dev/null 2>&1 &
for ((i=0; i<100; i++)); do
    [[ ! -s $state/watcher ]] || break
    sleep .05
done
[[ -s $state/watcher ]] || die "Tunnel monitor failed to start."
if (( controlled )); then
    printf 'READY\n'
    wait "$controller"
fi
# Publish only the kernel identifiers needed for unprivileged status checks.
# The private journal and credential directory stay root-only.
cat "$state/client" "$state/ifindex" > "$state/ready"
chmod 0644 "$state/ready"
mv -T "$state/ready" /run/outline-vpn.ready
trap - EXIT
log "VPN connected via $dev. Observed tunnel exit IP: $exit_ip"
