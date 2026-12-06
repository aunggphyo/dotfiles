#!/usr/bin/env bash
# Query the focused input context; fcitx5-remote -n can report the global default.
info=$(gdbus call --session --dest org.fcitx.Fcitx5 \
    --object-path /controller \
    --method org.fcitx.Fcitx.Controller1.CurrentInputMethodInfo 2>/dev/null) || exit 0

case "$info" in
    "('keyboard-mm',"*) printf '%s\n' '{"text":"mm","tooltip":"Burmese · Click to switch language"}' ;;
    "('keyboard-us',"*) printf '%s\n' '{"text":"en","tooltip":"English · Click to switch language"}' ;;
    *) printf '%s\n' '{"text":"","tooltip":""}' ;;
esac
