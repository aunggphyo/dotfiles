#!/usr/bin/env bash
# ==================================================
#  KoolDots (2026)
#  Project URL: https://github.com/LinuxBeginnings
#  License: GNU GPLv3
#  SPDX-License-Identifier: GPL-3.0-or-later
# ==================================================
# This script for selecting wallpapers (SUPER W)

# Close an open wallpaper picker before doing any thumbnail or monitor work.
rofi_theme="${XDG_CONFIG_HOME:-$HOME/.config}/hypr/rofi/config-wallpaper.rasi"
picker_closed=false
while read -r picker_pid; do
  mapfile -d '' -t picker_args < "/proc/$picker_pid/cmdline" 2>/dev/null || continue
  for picker_arg in "${picker_args[@]}"; do
    if [[ "$picker_arg" == "$rofi_theme" ]]; then
      kill "$picker_pid" 2>/dev/null && picker_closed=true
      break
    fi
  done
done < <(pgrep -u "$UID" -x rofi)
if [[ "$picker_closed" == true ]]; then
  exit 0
fi

# WALLPAPERS PATH
PICTURES_DIR="$(xdg-user-dir PICTURES 2>/dev/null || echo "$HOME/Pictures")"
wallDIR="$PICTURES_DIR/wallpapers"
SCRIPTSDIR="${XDG_CONFIG_HOME:-$HOME/.config}/hypr/scripts"
# shellcheck source=/dev/null
. "$SCRIPTSDIR/WallpaperCmd.sh"
wallpaper_current="${XDG_CONFIG_HOME:-$HOME/.config}/hypr/wallpaper_effects/.wallpaper_current"
wallpaper_link="${XDG_CONFIG_HOME:-$HOME/.config}/hypr/rofi/.current_wallpaper"
wallpaper_base="${XDG_CONFIG_HOME:-$HOME/.config}/hypr/wallpaper_effects/.wallpaper_base"

# Directory for swaync
iDIR="${XDG_CONFIG_HOME:-$HOME/.config}/swaync/images"

# swww/awww transition config
FPS=60
TYPE="random"
DURATION=2
BEZIER=".43,1.19,1,.4"
if [[ "$WWW_CMD" == "swww" || "$WWW_CMD" == "awww" ]]; then
  SWWW_PARAMS=(--transition-fps "$FPS" --transition-type "$TYPE" --transition-duration "$DURATION" --transition-bezier "$BEZIER")
else
  SWWW_PARAMS=()
fi


# Variables
focused_monitor=$(hyprctl monitors -j | jq -r '.[] | select(.focused) | .name')

per_monitor_wallpaper_current="${XDG_CONFIG_HOME:-$HOME/.config}/hypr/wallpaper_effects/.wallpaper_current_${focused_monitor}"
per_monitor_wallpaper_link="${XDG_CONFIG_HOME:-$HOME/.config}/hypr/rofi/.current_wallpaper_${focused_monitor}"
per_monitor_wallpaper_base="${XDG_CONFIG_HOME:-$HOME/.config}/hypr/wallpaper_effects/.wallpaper_base_${focused_monitor}"

# Ensure focused_monitor is detected
if [[ -z "$focused_monitor" ]]; then
  notify-send -i "$iDIR/error.png" "E-R-R-O-R" "Could not detect focused monitor"
  exit 1
fi

# Kill existing wallpaper daemons for video on the focused monitor only
kill_wallpaper_for_video() {
  pkill -f "mpvpaper.*$focused_monitor" 2>/dev/null
}

# Kill existing wallpaper daemons for image on the focused monitor only
kill_wallpaper_for_image() {
  pkill -f "mpvpaper.*$focused_monitor" 2>/dev/null
}

is_video() {
  [[ "${1,,}" =~ \.(mp4|mkv|mov|webm)$ ]]
}

# Keep row order deterministic and preserve paths containing whitespace.
mapfile -d '' -t PICS < <(find -L "$wallDIR" -type f \( \
  -iname "*.jpg" -o -iname "*.jpeg" -o -iname "*.png" -o -iname "*.gif" -o \
  -iname "*.bmp" -o -iname "*.tiff" -o -iname "*.webp" -o \
  -iname "*.mp4" -o -iname "*.mkv" -o -iname "*.mov" -o -iname "*.webm" \) -print0 | sort -z)

if (( ${#PICS[@]} == 0 )); then
  notify-send "Wallpaper picker" "No wallpapers found in $wallDIR"
  exit 0
fi

read_wallpaper_from_query() {
  local monitor="$1"
  [ -n "$monitor" ] || return 1
  [ -n "${WWW_CMD:-}" ] || return 1
  command -v "$WWW_CMD" >/dev/null 2>&1 || return 1
  "$WWW_CMD" query 2>/dev/null | awk -v mon="$monitor" '
    {
      line=$0
      sub(/^Monitor[[:space:]]+/, "", line)
      sub(/^:[[:space:]]*/, "", line)
      mon_name=line
      sub(/:.*/, "", mon_name)
      gsub(/^[[:space:]]+|[[:space:]]+$/, "", mon_name)
      if (mon_name != mon) next

      path=line
      sub(/^.*image:[[:space:]]*/, "", path)
      gsub(/^[[:space:]]+|[[:space:]]+$/, "", path)
      if (path != line && length(path) > 0) {
        print path
        exit
      }
    }
  '
}

read_video_wallpaper() {
  local pid path
  local -a args
  while read -r pid; do
    mapfile -d '' -t args 2>/dev/null < "/proc/$pid/cmdline" || continue
    [[ "${args[1]:-}" == "$focused_monitor" ]] || continue
    path="${args[-1]}"
    if [[ -f "$path" ]] && is_video "$path"; then
      printf '%s\n' "$path"
      return
    fi
  done < <(pgrep -u "$UID" -x mpvpaper)
}

CURRENT_MON_PIC_PATH="$(read_video_wallpaper)"
if [[ -z "$CURRENT_MON_PIC_PATH" ]]; then
  CURRENT_MON_PIC_PATH="$(read_wallpaper_from_query "$focused_monitor" 2>/dev/null || true)"
fi
if [[ -z "$CURRENT_MON_PIC_PATH" || ! -f "$CURRENT_MON_PIC_PATH" ]]; then
  if [[ -L "$per_monitor_wallpaper_link" ]]; then
    CURRENT_MON_PIC_PATH="$(readlink -f "$per_monitor_wallpaper_link" 2>/dev/null || true)"
  fi
  if [[ -z "$CURRENT_MON_PIC_PATH" || ! -f "$CURRENT_MON_PIC_PATH" ]] && [[ -f "$per_monitor_wallpaper_current" ]]; then
    CURRENT_MON_PIC_PATH="$per_monitor_wallpaper_current"
  fi
  if [[ -z "$CURRENT_MON_PIC_PATH" || ! -f "$CURRENT_MON_PIC_PATH" ]] && [[ -L "$wallpaper_link" ]]; then
    CURRENT_MON_PIC_PATH="$(readlink -f "$wallpaper_link" 2>/dev/null || true)"
  fi
  if [[ -z "$CURRENT_MON_PIC_PATH" || ! -f "$CURRENT_MON_PIC_PATH" ]] && [[ -f "$wallpaper_current" ]]; then
    CURRENT_MON_PIC_PATH="$wallpaper_current"
  fi
  if [[ ! -f "$CURRENT_MON_PIC_PATH" ]]; then
    CURRENT_MON_PIC_PATH=""
  fi
fi
wallpaper_icon() {
  local path="$1"
  local key icon
  if [[ "${path,,}" == *.gif ]] || is_video "$path"; then
    key=$(printf '%s' "$path" | sha256sum)
    icon="${XDG_CACHE_HOME:-$HOME/.cache}/wallpaper-picker/${key%% *}.png"
    if [[ ! -s "$icon" || "$path" -nt "$icon" ]]; then
      mkdir -p -- "${icon%/*}"
      if is_video "$path"; then
        ffmpeg -nostdin -v error -y -i "$path" -vf scale=160:100:force_original_aspect_ratio=decrease \
          -frames:v 1 "$icon" >/dev/null 2>&1 || icon=video-x-generic
      else
        magick "${path}[0]" -resize 160x100 "$icon" >/dev/null 2>&1 || icon=image-x-generic
      fi
    fi
  else
    icon="$path"
  fi
  if [[ "$icon" == *[$'\n\r\x1f']* ]]; then
    icon=image-x-generic
  fi
  printf '%s' "$icon"
}

wallpaper_row() {
  local label="$1" icon="$2"
  label="${label//[$'\n\r\x1f']/ }"
  printf '%s\0icon\x1f%s\n' "$label" "$icon"
}

# Apply Image Wallpaper
apply_image_wallpaper() {
  local image_path="$1"
  if [[ -z "$image_path" || ! -f "$image_path" ]]; then
    echo "Invalid image path: $image_path" >&2
    return 1
  fi

  kill_wallpaper_for_image

  wallpaper_ensure_daemon
  local resize_mode
  resize_mode="$(wallpaper_resize_mode "$image_path" "$focused_monitor")"
  "$WWW_CMD" img -o "$focused_monitor" --resize "$resize_mode" "$image_path" "${SWWW_PARAMS[@]}" || {
    sleep 0.2
    "$WWW_CMD" img -o "$focused_monitor" --resize "$resize_mode" "$image_path" "${SWWW_PARAMS[@]}"
  } || return 1

  # Persist per-monitor wallpaper selection
  mkdir -p "$(dirname "$per_monitor_wallpaper_current")" "$(dirname "$per_monitor_wallpaper_link")"
  ln -sf "$image_path" "$per_monitor_wallpaper_link" || true
  cp -f "$image_path" "$per_monitor_wallpaper_current" || true
  mkdir -p "$(dirname "$per_monitor_wallpaper_base")"
  cp -f "$image_path" "$per_monitor_wallpaper_base" || true
  cp -f "$image_path" "$wallpaper_base" || true

  # Run additional scripts (pass the image path to avoid cache race conditions)
  if ! "$SCRIPTSDIR/WallustSwww.sh" "$image_path"; then
    notify-send -i "$iDIR/error.png" "Wallust failed" "Wallpaper theme not refreshed"
    return 1
  fi
  sleep 0.5
  "$SCRIPTSDIR/Refresh.sh"
  sleep 0.3

}

apply_video_wallpaper() {
  local video_path="$1"

  # Check if mpvpaper is installed
  if ! command -v mpvpaper &>/dev/null; then
    notify-send -i "$iDIR/error.png" "E-R-R-O-R" "mpvpaper not found"
    return 1
  fi
  kill_wallpaper_for_video

  # Apply video wallpaper only to the focused monitor
  mpvpaper "$focused_monitor" -o "load-scripts=no no-audio --loop" "$video_path" &
}

main() {
  local choice path selected_file
  local -a rows=() rofi_args=(-i -dmenu -no-custom -format i -config "$rofi_theme")
  local random_pic="${PICS[RANDOM % ${#PICS[@]}]}"
  if [[ -n "$CURRENT_MON_PIC_PATH" ]]; then
    rows+=("$CURRENT_MON_PIC_PATH")
    rofi_args+=(-a 0 -selected-row 0)
  fi
  rows+=("$random_pic")
  for path in "${PICS[@]}"; do
    if [[ -n "$CURRENT_MON_PIC_PATH" && "$path" -ef "$CURRENT_MON_PIC_PATH" ]]; then
      continue
    fi
    rows+=("$path")
  done

  "$SCRIPTSDIR/RofiFocusedWallpaperLink.sh" >/dev/null 2>&1 || true
  choice=$(
    {
      local first=1
      if [[ -n "$CURRENT_MON_PIC_PATH" ]]; then
        wallpaper_row "${CURRENT_MON_PIC_PATH##*/}" "$(wallpaper_icon "$CURRENT_MON_PIC_PATH")"
        first=2
      fi
      wallpaper_row "Random wallpaper" 'media-playlist-shuffle'
      for path in "${rows[@]:first}"; do
        wallpaper_row "${path#"$wallDIR/"}" "$(wallpaper_icon "$path")"
      done
    } | rofi "${rofi_args[@]}"
  ) || return 0

  [[ "$choice" =~ ^(0|[1-9][0-9]*)$ ]] && ((choice < ${#rows[@]})) || return 1
  selected_file="${rows[choice]}"
  if is_video "$selected_file"; then
    apply_video_wallpaper "$selected_file"
  else
    apply_image_wallpaper "$selected_file"
  fi
}

# Check if rofi is already running
if pidof rofi >/dev/null; then
  pkill rofi
fi

main
