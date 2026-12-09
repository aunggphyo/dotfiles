#!/usr/bin/env bash
# ==================================================
#  KoolDots (2026)
#  Project URL: https://github.com/LinuxBeginnings
#  License: GNU GPLv3
#  SPDX-License-Identifier: GPL-3.0-or-later
# ==================================================
# Prefer the Rust Open-Meteo helper, then fall back to wttr.in.

SCRIPT_DIR="$(dirname "$0")"
BASH_FALLBACK="$SCRIPT_DIR/Weather.sh"

# Function to check network connectivity
check_network() {
    # Try multiple methods to check network
    if ping -c1 -W1 8.8.8.8 >/dev/null 2>&1; then
        return 0
    fi

    if ping -c1 -W1 1.1.1.1 >/dev/null 2>&1; then
        return 0
    fi

    if curl -sI --connect-timeout 2 --max-time 4 "https://api.open-meteo.com/" >/dev/null 2>&1; then
        return 0
    fi

    return 1
}

# If no network, return offline status immediately
if ! check_network; then
    echo '{"text":"󰖪", "alt":"Offline", "tooltip":"No network connection"}'
    exit 0
fi

run_fallback() {
    if [ -f "$BASH_FALLBACK" ]; then
        # Invoke via bash to avoid requiring +x and ensure consistent shell
        bash "$BASH_FALLBACK" "$@"
        return $?
    else
        echo "Weather fallback not found: $BASH_FALLBACK" >&2
        return 127
    fi
}

if "$HOME/.local/bin/dotfiles-desktop" --desktop weather; then
    exit 0
fi
run_fallback "$@"
