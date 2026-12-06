#!/usr/bin/env bash
# ==================================================
#  KoolDots (2026)
#  Project URL: https://github.com/LinuxBeginnings
#  License: GNU GPLv3
#  SPDX-License-Identifier: GPL-3.0-or-later
# ==================================================
# Cava supplies the spectrum; the desktop helper adds playerctl playback metadata.
set -euo pipefail
helper="$HOME/.local/bin/dotfiles-desktop"
command -v cava >/dev/null
command -v playerctl >/dev/null
[[ -x "$helper" ]]

config_file="$(mktemp "${XDG_RUNTIME_DIR:-/tmp}/waybar-cava.XXXXXX.conf")"
cleanup() {
  pkill -P "$$" 2>/dev/null || true
  rm -f "$config_file"
}
trap cleanup EXIT
trap 'exit 0' INT TERM

cat >"$config_file" <<EOF
[general]
framerate = 30
bars = 8
sleep_timer = 0
sensitivity = 120

[input]
method = pulse
source = auto

[output]
method = raw
raw_target = /dev/stdout
data_format = ascii
ascii_max_range = 7
EOF

# Background the pipeline so signal traps run promptly and reap both children.
cava -p "$config_file" | "$helper" --desktop audio-visualizer &
wait "$!"
