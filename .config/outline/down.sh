#!/usr/bin/bash
set -Eeuo pipefail
set +x
export PATH=/usr/local/sbin:/usr/local/bin:/usr/bin LC_ALL=C
umask 077

state=/run/outline-vpn
lock=/run/outline-vpn.lock
table=51888
proto=242
mark=51888
log() { printf '%s\n' "$*" >&2; }
die() { log "$*"; exit 1; }
require() {
    (( EUID == 0 )) || die "Run this script with sudo."
    local cmd
    for cmd in "$@"; do command -v "$cmd" >/dev/null || die "Missing dependency: $cmd"; done
}
lock_network() {
    exec 9>"$lock"
    flock -x 9
}
# Only signal the exact process recorded at launch. A pidfd also closes
# the race between checking /proc and sending the signal.
stop_process() {
    [[ -s $state/$1 ]] || return 0
    python3 - "$state/$1" "$BASHPID" <<'PY'
import os, select, signal, sys
pid, start = map(int, open(sys.argv[1]).read().split())
if pid == int(sys.argv[2]):
    sys.exit(0)
try:
    fd = os.pidfd_open(pid)
    if int(open(f"/proc/{pid}/stat").read().rsplit(")", 1)[1].split()[19]) != start:
        sys.exit(0)
    poll = select.poll()
    poll.register(fd, select.POLLIN)
    for sig, timeout in [(signal.SIGTERM, 4000), (signal.SIGKILL, 2000)]:
        signal.pidfd_send_signal(fd, sig)
        if poll.poll(timeout):
            sys.exit(0)
    sys.exit("Session process did not exit")
except (FileNotFoundError, ProcessLookupError):
    pass
PY
}
remove_ip() {
    local err
    if err=$(ip "$@" 2>&1); then return 0; fi
    case $err in
        *'No such process'*|*'No such file or directory'*|*'Cannot find device'*|*'No such device'*) return 0 ;;
    esac
    log "$err"; return 1
}
restore() {
    [[ -d $state ]] || { log "VPN already down."; return 0; }
    rm -f -- /run/outline-vpn.ready || return 1
    local entry nft_list token current fam before now
    local -a args records
    # Each NUL-separated record is atomically published before its operation.
    # Route/rule deletions include the private table, protocol and selectors.
    shopt -s nullglob
    records=("$state"/op.*)
    local i
    for ((i=${#records[@]}-1; i>=0; i--)); do
        entry=${records[i]}
        mapfile -d '' -t args < "$entry"
        remove_ip "${args[@]}" || return 1
        rm -- "$entry" || return 1
    done
    stop_process watcher || return 1
    stop_process client || return 1
    # The nonpersistent TUN and its per-link resolved settings disappear
    # when the last TUN fd closes. Never delete a device by its name.
    if [[ -s $state/ifindex && -r /sys/class/net/tun0/ifindex ]]; then
        read -r current </sys/class/net/tun0/ifindex || return 1
        [[ $current != "$(<"$state/ifindex")" ]] || {
            log "The original tun0 is still attached. Retaining firewall and recovery state."; return 1;
        }
    fi
    if [[ -f $state/firewall ]]; then
        token=$(<"$state/token")
        nft_list=$(nft -j list tables) || return 1
        if jq -e 'any(.nftables[].table?; .family=="inet" and .name=="outline_vpn")' <<<"$nft_list" >/dev/null; then
            current=$(nft -j list table inet outline_vpn) || return 1
            jq -e --arg t "$token" 'any(.nftables[].table?; .comment==$t)' <<<"$current" >/dev/null ||
                { log "Firewall ownership changed. Recovery state retained."; return 1; }
            nft delete table inet outline_vpn || return 1
        fi
    fi
    for fam in 4 6; do
        before=$state/main$fam
        [[ -f $before ]] || continue
        now=$(ip -"$fam" route show table main default) || return 1
        if [[ $now != "$(<"$before")" ]]; then
            log "IPv$fam defaults changed externally during the session. Preserved the current configuration."
        fi
    done
    rm -r -- "$state" || return 1
    log "VPN down. Removed session networking and restored use of the underlying routes and DNS."
}
if [[ ${BASH_SOURCE[0]} == "$0" ]]; then
    require flock ip nft jq python3
    lock_network
    trap '' HUP INT TERM
    restore
fi
