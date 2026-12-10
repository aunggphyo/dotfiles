#!/usr/bin/env bash
set -euo pipefail
umask 022

usage() {
    printf 'Usage: sudo %s [--install-only]\n' "$0"
}

case "${1:-}" in
    -h|--help) usage; exit 0 ;;
    ''|--install-only) ;;
    *) usage >&2; exit 2 ;;
esac
if (( $# > 1 )); then
    usage >&2
    exit 2
fi
if (( EUID != 0 )); then
    printf 'Run this installer with sudo.\n' >&2
    exit 1
fi
if ! command -v sddm-greeter-qt6 >/dev/null; then
    printf 'Install the Arch Linux sddm package with its Qt 6 greeter first.\n' >&2
    exit 1
fi

source_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)/theme"
theme_name=eclipse-mountain
theme_dir=/usr/share/sddm/themes
destination="$theme_dir/$theme_name"

install -d -m 0755 -- "$theme_dir"
staging="$(mktemp -d "$theme_dir/.$theme_name.XXXXXXXX")"
config_new=
cleanup() {
    rm -rf -- "$staging"
    if [[ -n "$config_new" ]]; then
        rm -f -- "$config_new"
    fi
}
trap cleanup EXIT

# Materialize the shared repo assets in the installed theme.
cp -RL -- "$source_dir/." "$staging/"
chmod -R a+rX -- "$staging"
chmod 0755 -- "$staging"
if [[ -L "$destination" || ( -e "$destination" && ! -d "$destination" ) ]]; then
    printf 'Expected a theme directory at %s.\n' "$destination" >&2
    exit 1
elif [[ -d "$destination" ]]; then
    cp -RT -- "$staging" "$destination"
else
    mv -T -- "$staging" "$destination"
fi
printf 'Installed %s\n' "$destination"
if [[ "${1:-}" == --install-only ]]; then
    exit 0
fi

# SDDM reads /etc/sddm.conf after its drop-in directories.
config="$(realpath -m /etc/sddm.conf)"
config_new="$(mktemp "$(dirname -- "$config")/.sddm.conf.XXXXXXXX")"
config_source=/dev/null
if [[ -e "$config" ]]; then
    config_source="$config"
fi
awk -v theme="$theme_name" '
    /^[[:space:]]*\[[^]]+\]/ {
        in_theme = ($0 ~ /^[[:space:]]*\[Theme\][[:space:]]*$/)
        print
        if (in_theme && !selected) {
            print "Current=" theme
            selected = 1
        }
        next
    }
    in_theme && /^[[:space:]]*Current[[:space:]]*=/ { next }
    { print }
    END {
        if (!selected) {
            if (NR) print ""
            print "[Theme]"
            print "Current=" theme
        }
    }
' "$config_source" > "$config_new"

if ! cmp -s -- "$config_source" "$config_new"; then
    if [[ -e "$config" ]]; then
        backup="$(mktemp "$config.eclipse-backup.XXXXXXXX")"
        cp -p -- "$config" "$backup"
        chmod --reference="$config" -- "$config_new"
        chown --reference="$config" -- "$config_new"
        printf 'Saved existing SDDM configuration to %s\n' "$backup"
    else
        chmod 0644 -- "$config_new"
    fi
    mv -T -- "$config_new" "$config"
fi
printf 'Selected %s for the next SDDM start.\n' "$theme_name"
