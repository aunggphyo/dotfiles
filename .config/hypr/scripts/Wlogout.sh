#!/usr/bin/env bash
# ==================================================
#  KoolDots (2026)
#  Project URL: https://github.com/LinuxBeginnings
#  License: GNU GPLv3
#  SPDX-License-Identifier: GPL-3.0-or-later
# ==================================================
# Compact solid power menu, matched to Waybar and SwayNC.
set -euo pipefail
if pgrep -x wlogout >/dev/null; then
    pkill -x wlogout
    hyprctl keyword gestures:workspace_swipe true >/dev/null 2>&1 || true
    exit 0
fi

# Keep the menu modal with respect to workspace navigation gestures.
hyprctl keyword gestures:workspace_swipe false >/dev/null 2>&1 || true
restore_workspace_swipe() {
    hyprctl keyword gestures:workspace_swipe true >/dev/null 2>&1 || true
}
trap restore_workspace_swipe EXIT INT TERM
config_dir="${XDG_CONFIG_HOME:-$HOME/.config}/wlogout"
cd "$config_dir"

# GTK layer-shell margins use logical pixels, accounting for monitor scaling.
monitor_info=$(hyprctl -j monitors 2>/dev/null | jq -r '
    to_entries[] | select(.value.focused == true) |
    [.key, (.value.width / .value.scale | floor),
     (.value.height / .value.scale | floor)] | @tsv') || monitor_info=""
monitor=0
width=1280
height=720
if [[ "$monitor_info" =~ ^[0-9]+[[:space:]]+[0-9]+[[:space:]]+[0-9]+$ ]]; then
    read -r monitor width height <<< "$monitor_info"
fi
horizontal=$(( (width - 640) / 2 ))
vertical=$(( (height - 360) / 2 ))
(( horizontal >= 16 )) || horizontal=16
(( vertical >= 16 )) || vertical=16
wlogout --protocol layer-shell --no-span --primary-monitor "$monitor" \
    -b 3 -c 10 -r 10 -L "$horizontal" -R "$horizontal" \
    -T "$vertical" -B "$vertical" \
    -l "$config_dir/layout" -C "$config_dir/style.css"
