#!/usr/bin/env bash
# Route IPv4 system traffic through an Outline key using shadowsocks-rust TUN.
# Run interactively; Ctrl+C restores the original default route.
set -Eeuo pipefail

readonly TUN="${OUTLINE_TUN_NAME:-ss-tun}"
readonly TUN_ADDRESS="${OUTLINE_TUN_ADDRESS:-10.254.0.1/30}"
readonly TUN_PEER="${OUTLINE_TUN_PEER:-10.254.0.2}"

SSLOCAL="$(command -v sslocal || true)"
if [[ -z "$SSLOCAL" && -n "${SUDO_USER:-}" ]]; then
  user_home="$(getent passwd "$SUDO_USER" | cut -d: -f6)"
  if [[ -x "$user_home/.cargo/bin/sslocal" ]]; then
    SSLOCAL="$user_home/.cargo/bin/sslocal"
  fi
fi

for tool in ip python3 getent; do
  command -v "$tool" >/dev/null 2>&1 || {
    printf 'Missing required command: %s\n' "$tool" >&2
    if [[ "$tool" == sslocal ]]; then
      printf 'Install with TUN support: cargo install shadowsocks-rust --features local-tun\n' >&2
    fi
    exit 127
  }
done
if [[ -z "$SSLOCAL" ]]; then
  printf 'Missing required command: sslocal\n' >&2
  printf 'As your normal user (without sudo), install it with:\n  cargo install shadowsocks-rust --features local-tun\n' >&2
  exit 127
fi

if [[ $EUID -ne 0 ]]; then
  printf 'Run with sudo: sudo %q\n' "$0" >&2
  exit 1
fi

if ! "$SSLOCAL" --help 2>&1 | grep -q -- '--tun-interface-name'; then
  printf 'This sslocal build does not advertise TUN support. Reinstall with: cargo install shadowsocks-rust --features local-tun\n' >&2
  exit 1
fi

read -r -s -p 'Paste Outline access key (ss://): ' key
printf '\n' >&2
[[ "$key" == ss://* ]] || { printf 'Expected an ss:// Outline key.\n' >&2; exit 2; }

# Extract the remote endpoint so it stays reachable through the original route
# after the default route is moved to the TUN interface.
read -r server_host server_port < <(KEY="$key" python3 - <<'PY'
import os
from urllib.parse import urlsplit
u = urlsplit(os.environ["KEY"])
if u.scheme != "ss" or not u.hostname or not u.port:
    raise SystemExit("Could not parse Outline key endpoint")
print(u.hostname, u.port)
PY
)
server_ip="$(getent ahostsv4 "$server_host" | awk 'NR == 1 {print $1}')"
[[ -n "$server_ip" ]] || { printf 'Could not resolve Outline server: %s\n' "$server_host" >&2; exit 1; }

old_default="$(ip -4 route show default | head -n1)"
[[ -n "$old_default" ]] || { printf 'No existing IPv4 default route found.\n' >&2; exit 1; }
read -r -a route_parts <<<"$old_default"
route_args=()
for ((i=1; i<${#route_parts[@]}; i++)); do
  [[ "${route_parts[i]}" == metric ]] && break
  route_args+=("${route_parts[i]}")
done

created_tun=0
route_changed=0
sslocal_pid=""
cleanup() {
  local status=$?
  trap - EXIT INT TERM
  if [[ -n "$sslocal_pid" ]] && kill -0 "$sslocal_pid" 2>/dev/null; then
    kill -TERM "$sslocal_pid" 2>/dev/null || true
    wait "$sslocal_pid" 2>/dev/null || true
  fi
  if (( route_changed )); then
    ip -4 route del default dev "$TUN" 2>/dev/null || true
    ip -4 route add "${route_args[@]}" 2>/dev/null || true
  fi
  ip -4 route del "$server_ip/32" 2>/dev/null || true
  if (( created_tun )); then
    ip link del "$TUN" 2>/dev/null || true
  fi
  exit "$status"
}
trap cleanup EXIT INT TERM

if ip link show "$TUN" >/dev/null 2>&1; then
  printf 'Interface %s already exists; refusing to change it.\n' "$TUN" >&2
  exit 1
fi

ip tuntap add dev "$TUN" mode tun
created_tun=1
ip address add "$TUN_ADDRESS" dev "$TUN"
ip link set dev "$TUN" up

# Explicit host route prevents the Shadowsocks transport from entering its own tunnel.
ip -4 route add "$server_ip/32" "${route_args[@]}" 2>/dev/null || true

"$SSLOCAL" --protocol tun --server-url "$key" \
  --tun-interface-name "$TUN" &
sslocal_pid=$!
unset key

for _ in {1..50}; do
  kill -0 "$sslocal_pid" 2>/dev/null || { wait "$sslocal_pid"; exit 1; }
  ip link show "$TUN" | grep -q 'state UP' && break
  sleep 0.1
done

ip -4 route replace default via "$TUN_PEER" dev "$TUN"
route_changed=1
printf 'Outline TUN is active for IPv4. Ctrl+C restores the previous default route.\n' >&2
printf 'DNS and IPv6 are not redirected by this script.\n' >&2
wait "$sslocal_pid"
