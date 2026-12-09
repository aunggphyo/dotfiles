#!/usr/bin/env bash
set -euo pipefail

case "${1:-update}" in
    update|--install) mode=${1:-update} ;;
    *) echo "Usage: sudo $0 [--install]" >&2; exit 2 ;;
esac

if (( EUID != 0 )); then echo "Run this script with sudo." >&2; exit 1; fi

# Resolve the destination so an existing administrator-managed symlink survives.
mkdir -p /etc/pacman.d
exec 9</etc/pacman.d
flock -x 9
mirrorlist=$(realpath -m /etc/pacman.d/mirrorlist)
work=$(mktemp -d -- "$(dirname -- "$mirrorlist")/.dotfiles-mirrors.XXXXXXXX")
config_stage=
trap 'rm -rf -- "$work"; if [[ -n $config_stage ]]; then rm -f -- "$config_stage"; fi' EXIT

replace_file() {
    local staged=$1 dest=$2 backup
    if [[ -e $dest ]]; then
        [[ -f $dest ]] || { echo "Expected a file at $dest" >&2; return 1; }
        if cmp -s -- "$staged" "$dest"; then return; fi
        backup=$(mktemp -- "$dest.bak.XXXXXXXX")
        if ! cp --preserve=all -- "$dest" "$backup"; then
            rm -f -- "$backup"
            echo "Backup failed for $dest" >&2
            return 1
        fi
        echo "Backup: $backup"
        chown --reference="$dest" "$staged"
        chmod --reference="$dest" "$staged"
    else
        chmod 0644 "$staged"
    fi
    mv -fT -- "$staged" "$dest"
}

if [[ $mode == update ]]; then
    reflector --country Japan,Taiwan,Singapore,KR --protocol https --latest 20 \
        --sort rate --save "$work/raw"
elif [[ -f $mirrorlist ]] && grep -Eq '^[[:space:]]*(Server|Include)[[:space:]]*=[[:space:]]*[^[:space:]#]' "$mirrorlist"; then
    echo "Keeping configured mirrors in $mirrorlist"
else
    cp -- "$(dirname -- "$0")/mirrorlist" "$work/raw"
fi

if [[ -f $work/raw ]]; then
    # Preserve rate order and comments. Require a primary and two fallbacks.
    awk '
        /^[[:space:]]*(#|$)/ { print; next }
        $1 == "Server" && $2 == "=" && NF == 3 && $3 ~ /^https:\/\/[^/[:space:]]+\/.*\$repo\/os\/\$arch\/?$/ {
            if (!seen[$3]++) { print; count++ }
            next
        }
        { bad = 1 }
        END { if (bad || count < 3) exit 1 }
    ' "$work/raw" > "$work/mirrorlist" || { echo "Invalid mirrorlist or too few distinct servers" >&2; exit 1; }
    replace_file "$work/mirrorlist" "$mirrorlist"
elif [[ $mode == update ]]; then
    echo "Reflector produced no mirrorlist" >&2
    exit 1
fi

if [[ $mode == --install ]]; then
    config=$(realpath -e /etc/pacman.conf)
    if [[ $(pacman-conf --config "$config" ParallelDownloads) == 10 ]]; then exit 0; fi
    config_stage=$(mktemp -- "$config.XXXXXXXX")
    awk '
        /^[[:space:]]*\[/ {
            if (options) print "ParallelDownloads = 10"
            options = ($0 ~ /^[[:space:]]*\[options\][[:space:]]*(#.*)?$/)
            if (options) found = 1
        }
        options && /^[[:space:]]*ParallelDownloads[[:space:]]*=/ { next }
        { print }
        END {
            if (!found) exit 1
            if (options) print "ParallelDownloads = 10"
        }
    ' "$config" > "$config_stage"
    [[ $(pacman-conf --config "$config_stage" ParallelDownloads) == 10 ]] || {
        echo "Could not verify ParallelDownloads in $config" >&2; exit 1;
    }
    replace_file "$config_stage" "$config"
fi
