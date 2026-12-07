#!/usr/bin/env bash
# Try ExpressVPN regions in CLI order, moving on when a connection fails.
set -u

cli="${EXPRESSVPNCTL:-expressvpnctl}"

if ! command -v "$cli" >/dev/null 2>&1; then
  echo "ExpressVPN CLI not found: $cli" >&2
  exit 127
fi

regions=$("$cli" -t 10 get regions) || {
  echo "Could not get ExpressVPN regions" >&2
  exit 1
}

while IFS= read -r region; do
  region=${region//$'\r'/}
  [[ -z "$region" ]] && continue
  printf 'Trying region: %s\n' "$region"
  if ! "$cli" -t 10 connect "$region"; then
    printf 'Failed to start connection to %s; trying next region.\n' "$region" >&2
    continue
  fi

  deadline=$((SECONDS + 10))
  while (( SECONDS < deadline )); do
    state=$("$cli" -t 2 get connectionstate 2>/dev/null) || state=""
    case "${state,,}" in
      connected)
        printf 'Connected to region: %s\n' "$region"
        exit 0
        ;;
      connecting|reconnecting)
        sleep 1
        ;;
      *)
        printf 'Connection state is %s; trying next region.\n' "${state:-unknown}" >&2
        break
        ;;
    esac
  done
  printf 'Connection to %s did not complete within 10 seconds; trying next region.\n' "$region" >&2
done <<< "$regions"

echo "Could not connect to any ExpressVPN region" >&2
exit 1
