#!/usr/bin/env bash
# ==================================================
#  KoolDots (2026)
#  Project URL: https://github.com/LinuxBeginnings
#  License: GNU GPLv3
#  SPDX-License-Identifier: GPL-3.0-or-later
# ==================================================
# Spotlight toggle script

config_home="${XDG_CONFIG_HOME:-$HOME/.config}"
spotlight="$config_home/quickshell/app_launcher/shell.qml"

if qs kill -p "$spotlight" >/dev/null 2>&1; then
  exit 0
fi

if pidof rofi >/dev/null 2>&1; then
  pkill -x rofi 2>/dev/null || pkill rofi 2>/dev/null || true
  exit 0
fi

exec qs -n -p "$spotlight"
