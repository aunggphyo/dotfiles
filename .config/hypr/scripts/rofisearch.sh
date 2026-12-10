#!/usr/bin/env bash
# ==================================================
#  KoolDots (2026)
#  Project URL: https://github.com/LinuxBeginnings
#  License: GNU GPLv3
#  SPDX-License-Identifier: GPL-3.0-or-later
# ==================================================
# For Searching via web browsers

# Define the path to the config files
lua_user_defaults=${XDG_CONFIG_HOME:-$HOME/.config}/hypr/user_configs/user_defaults.lua
lua_sys_defaults=${XDG_CONFIG_HOME:-$HOME/.config}/hypr/lua/user_defaults.lua

if ! command -v jq >/dev/null 2>&1; then
    notify-send -u low "Rofi Search" "jq is required for URL encoding. Please install jq."
    exit 1
fi

Search_Engine=""

# 1. Check Lua user defaults
if [[ -f "$lua_user_defaults" ]]; then
    lua_engine=$(sed -nE 's/^[[:space:]]*KOOLDOTS_DEFAULTS\.(search_engine|Search_Engine)[[:space:]]*=[[:space:]]*["'\'']([^"'\'']+)["'\''][[:space:]]*(;?([[:space:]]*--.*)?)?$/\2/p' "$lua_user_defaults" | tail -n1)
    [[ -n "$lua_engine" ]] && Search_Engine="$lua_engine"
fi

# 2. Check Lua system defaults if still unset
if [[ -z "$Search_Engine" && -f "$lua_sys_defaults" ]]; then
    sys_engine=$(sed -nE 's/^[[:space:]]*KOOLDOTS_DEFAULTS\.(search_engine|Search_Engine)[[:space:]]*=[[:space:]]*["'\'']([^"'\'']+)["'\''][[:space:]]*(;?([[:space:]]*--.*)?)?$/\2/p' "$lua_sys_defaults" | tail -n1)
    [[ -n "$sys_engine" ]] && Search_Engine="$sys_engine"
fi

# Fallback default
if [[ -z "$Search_Engine" ]]; then
    Search_Engine="https://www.google.com/search?q={}"
fi

# Rofi theme and message
rofi_theme="${XDG_CONFIG_HOME:-$HOME/.config}/hypr/rofi/config-search.rasi"
msg='Search via default browser'

# Kill Rofi if already running before execution
if pgrep -x "rofi" >/dev/null; then
    pkill rofi
fi

# Open Rofi and pass the selected query to xdg-open for the configured search engine
"${XDG_CONFIG_HOME:-$HOME/.config}/hypr/scripts/rofifocusedwallpaperlink.sh" >/dev/null 2>&1 || true
popup_theme="$(python3 "${XDG_CONFIG_HOME:-$HOME/.config}/hypr/scripts/popup-theme.py" --rofi)" || {
    notify-send -u low "Google Search" "Could not read the active Waybar theme."
    exit 1
}
query=$(printf '' | rofi -dmenu -config "$rofi_theme" -theme-str "$popup_theme" -mesg "$msg")

if [[ -z "$query" ]]; then
    exit 0
fi

encoded_query=$(printf '%s' "$query" | jq -sRr @uri)
if [[ "$Search_Engine" == *"{}"* ]]; then
    search_url="${Search_Engine//\{\}/$encoded_query}"
else
    search_url="${Search_Engine}${encoded_query}"
fi
# Focus the default HTTPS handler before opening the URL so the browser can
# reuse its active window, including when that window is on another workspace.
focus_browser() {
    local browser_desktop browser_id wm_class="" data_dir desktop_file address
    local -a data_dirs

    command -v hyprctl >/dev/null 2>&1 || return 0
    browser_desktop="$(xdg-mime query default x-scheme-handler/https 2>/dev/null)"
    if [[ -z "$browser_desktop" ]]; then
        browser_desktop="$(xdg-settings get default-web-browser 2>/dev/null)"
    fi
    [[ -n "$browser_desktop" ]] || return 0
    browser_id="${browser_desktop%.desktop}"

    IFS=: read -r -a data_dirs <<< "${XDG_DATA_HOME:-$HOME/.local/share}:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}"
    for data_dir in "${data_dirs[@]}"; do
        desktop_file="$data_dir/applications/$browser_desktop"
        [[ -f "$desktop_file" ]] || continue
        wm_class="$(awk '
            /^\[Desktop Entry\][[:space:]]*$/ { in_entry = 1; next }
            /^\[/ { in_entry = 0 }
            in_entry && /^StartupWMClass=/ {
                sub(/^StartupWMClass=/, "")
                sub(/\r$/, "")
                print
                exit
            }
        ' "$desktop_file")"
        break
    done

    address="$(hyprctl clients -j 2>/dev/null | jq -r \
        --arg desktop "$browser_id" --arg wm_class "$wm_class" '
        ([$desktop, $wm_class] | map(ascii_downcase) | map(select(length > 0))) as $classes
        | map(select(.mapped != false)
            | select(([.class, .initialClass] | map((. // "") | ascii_downcase))
                | any(. as $class | $classes | index($class))))
        | sort_by(if (.focusHistoryID // -1) < 0 then 2147483647 else .focusHistoryID end)
        | .[0].address // empty
    ')"
    if [[ "$address" =~ ^0x[[:xdigit:]]+$ ]]; then
        hyprctl dispatch "hl.dsp.focus({window = \"address:$address\"})" >/dev/null 2>&1 || true
    fi
}

focus_browser
xdg-open "$search_url" >/dev/null 2>&1 &
