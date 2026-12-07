#!/usr/bin/env bash
set -euo pipefail

if ! command -v sslocal >/dev/null 2>&1; then
  printf 'Error: sslocal is not installed. Install shadowsocks-rust first.\n' >&2
  exit 127
fi

if [[ -n "${OUTLINE_KEY:-}" ]]; then
  key="$OUTLINE_KEY"
else
  read -r -s -p 'Paste Outline access key: ' key
  printf '\n' >&2
fi

if [[ "$key" != ss://* ]]; then
  printf 'Error: expected an Outline Shadowsocks key beginning with ss://\n' >&2
  exit 2
fi

listen_address="${OUTLINE_LISTEN_ADDRESS:-127.0.0.1:1080}"
printf 'Starting local SOCKS5 proxy on %s (Ctrl+C to stop).\n' "$listen_address" >&2
exec sslocal --server-url "$key" --local-address "$listen_address"
