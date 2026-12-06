#!/usr/bin/env bash
# Rebuild the media timeline without replacing the distro's SwayNC package.
set -euo pipefail
config_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
for tool in git meson ninja valac blueprint-compiler sassc; do
    command -v "$tool" >/dev/null || {
        echo "Missing $tool. On Arch: sudo pacman -S --needed base-devel git meson ninja vala blueprint-compiler sassc" >&2
        exit 1
    }
done
build_root=$(mktemp -d "${TMPDIR:-/tmp}/swaync-media.XXXXXXXX")
trap 'rm -rf -- "$build_root"' EXIT
git clone --depth 1 --branch v0.12.7 https://github.com/ErikReider/SwayNotificationCenter.git "$build_root/source"
# Pin the version this patch was tested against.
test "$(git -C "$build_root/source" rev-parse HEAD)" = 25044b7ba9880df4e443385516a7aabe8868e953
git -C "$build_root/source" apply "$config_dir/patches/media-progress.patch"
meson setup "$build_root/build" "$build_root/source" --prefix="$HOME/.local" --sysconfdir=/etc --buildtype=release -Dman-pages=false -Dsystemd-service=false
meson compile -C "$build_root/build"
meson test -C "$build_root/build" --print-errorlogs
install -Dm755 "$build_root/build/src/swaync" "$HOME/.local/bin/swaync-media"
mkdir -p "${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/swaync.service.d"
cat > "${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/swaync.service.d/media-progress.conf" <<'UNIT'
[Service]
ExecStart=
ExecStart=%h/.local/bin/swaync-media
UNIT
systemctl --user daemon-reload
systemctl --user restart swaync.service
echo 'SwayNC media progress installed and restarted.'
