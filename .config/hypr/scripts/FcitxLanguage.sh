#!/usr/bin/env bash
# Query the focused input context; fcitx5-remote -n can report the global default.
info=$(gdbus call --session --dest org.fcitx.Fcitx5 \
    --object-path /controller \
    --method org.fcitx.Fcitx.Controller1.CurrentInputMethodInfo 2>/dev/null) || {
    printf '%s\n' '{"text":"\u200b","class":"unknown","tooltip":"Input method unavailable"}'
    exit 0
}

case "$info" in
    "('keyboard-mm',"*) printf '%s\n' '{"text":"\u200b","class":"mm","tooltip":"Myanmar · Click to switch language"}' ;;
    "('keyboard-us',"*) printf '%s\n' '{"text":"\u200b","class":"en","tooltip":"English (US) · Click to switch language"}' ;;
    *) printf '%s\n' '{"text":"\u200b","class":"unknown","tooltip":"Input method unavailable"}' ;;
esac
