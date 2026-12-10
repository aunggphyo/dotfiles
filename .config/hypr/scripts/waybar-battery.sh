#!/usr/bin/env bash
set -eu -o pipefail

# UPower's display device combines the batteries that power the system.
battery=$(busctl --system --json=short call org.freedesktop.UPower \
    /org/freedesktop/UPower/devices/DisplayDevice org.freedesktop.DBus.Properties \
    GetAll s org.freedesktop.UPower.Device 2>/dev/null) || exit 0

case "$(powerprofilesctl get 2>/dev/null || true)" in
    power-saver) profile='Power Saver' ;;
    balanced) profile=Balanced ;;
    performance) profile=Performance ;;
    *) profile=Unavailable ;;
esac

jq -c --arg profile "$profile" '
    def duration:
        "\(. / 3600 | floor) h \(. / 60 | floor % 60) min";
    .data[0]
    | select(.Type.data == 2 and .IsPresent.data)
    | (.Percentage.data | round | [0, ., 100] | sort | .[1]) as $capacity
    | .State.data as $state
    | ["\udb80\udc8e", "\udb80\udc7a", "\udb80\udc7b", "\udb80\udc7c",
       "\udb80\udc7d", "\udb80\udc7e", "\udb80\udc7f", "\udb80\udc80",
       "\udb80\udc81", "\udb80\udc82", "\udb80\udc79"] as $icons
    | (if $state == 1 then {class: "charging", label: "Charging", icon: "\udb80\udc84", time: .TimeToFull.data}
       elif $state == 4 then {class: "full", label: "Full"}
       elif $state == 5 then {class: "plugged", label: "Plugged", icon: "\udb85\ude16"}
       elif $state == 3 then {class: "empty", label: "Empty"}
       elif $state == 2 or $state == 6 then {class: "discharging", label: "On battery", time: .TimeToEmpty.data}
       else {class: "unknown", label: "Battery"} end) as $status
    | {
        text: "\($status.icon // $icons[($capacity / 10 | floor)]) \($capacity)%",
        class: ([$status.class] +
            if $capacity <= 15 then ["critical"] elif $capacity <= 30 then ["warning"]
            elif $capacity >= 95 then ["good"] else [] end),
        tooltip: (
            [$status.label]
            + (if ($status.time // 0) > 0 then [$status.time | duration] else [] end)
            + ["\((.EnergyRate.data // 0) * 10 | round / 10) W"]
            | join(" · ") + "\rPower mode: \($profile)\rClick to switch power mode"
        )
    }
' <<< "$battery"
