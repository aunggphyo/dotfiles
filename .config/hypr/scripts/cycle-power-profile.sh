#!/usr/bin/env bash
set -eu

# Serialize clicks from multiple Waybar instances before reading the profile.
exec 9> "${XDG_RUNTIME_DIR:?}/waybar-power-profile.lock"
flock -x 9

if ! current=$(powerprofilesctl get); then
    notify-send -a Waybar 'Power mode' 'Power profiles are unavailable.'
    exit 1
fi

case "$current" in
    power-saver) next=balanced ;;
    balanced)
        if ! profiles=$(powerprofilesctl list); then
            notify-send -a Waybar 'Power mode' 'Could not read available power profiles.'
            exit 1
        fi
        if grep -Eq '^[[:space:]*]*performance:' <<< "$profiles"; then
            next=performance
        else
            next=power-saver
        fi
        ;;
    *) next=power-saver ;;
esac

label=${next/-/ }
if ! powerprofilesctl set "$next"; then
    notify-send -a Waybar 'Power mode' "Could not switch to ${label^}."
    exit 1
fi
notify-send --transient -a Waybar -i preferences-system-power 'Power mode' "${label^}"
