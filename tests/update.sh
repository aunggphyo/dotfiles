#!/usr/bin/env bash
# Exercise the piped installer without touching the real home, packages or CLI.
set -euo pipefail
installer="$(cd "$(dirname "$0")/.." && pwd)/install.sh"
tmp="$(mktemp -d)"
trap 'rm -rf -- "$tmp"' EXIT
export HOME="$tmp/home" PATH="$tmp/bin:$PATH"
mkdir -p "$HOME" "$tmp/bin" "$tmp/origin/src"
cd "$tmp/origin"
git init -q -b main
touch Cargo.toml Cargo.lock src/main.rs snapshot.json
echo /target/ > .gitignore
git add .
git -c user.name=test -c user.email=test@example.org commit -qm base
base="$(git rev-parse HEAD)"
git clone -q --depth 1 "file://$PWD" "$HOME/dotfiles"
echo change >> src/main.rs
git -c user.name=test -c user.email=test@example.org commit -qam next
target="$(git rev-parse HEAD)"
for tool in pacman pkg-config; do
    printf '#!/bin/sh\nexit 0\n' > "$tmp/bin/$tool"
done
printf '#!/bin/sh\necho rustc 1.90.0\n' > "$tmp/bin/rustc"
cat > "$tmp/bin/cargo" <<'CARGO'
#!/bin/bash
set -eu
[[ "$1" == --version ]] && exit 0
[[ "$1" == build ]]
echo build >> "$HOME/log"
[[ ! -f "$HOME/fail" ]] || exit 8
mkdir -p target/release
cat > target/release/arch <<'CLI'
#!/bin/bash
set -eu
[[ "$*" == "${EXPECTED_UPDATE:-update}" && "$ARCH_REPO" == "$HOME/dotfiles" ]]
echo update >> "$HOME/log"
CLI
chmod +x target/release/arch
CARGO
cat > "$tmp/bin/notify-send" <<'NOTIFY'
#!/bin/bash
echo "$*" >> "$HOME/notifications"
NOTIFY
chmod +x "$tmp/bin/"*
update() { bash -s -- --update < "$installer"; }
pending="$HOME/.local/state/arch/update-base"
touch "$HOME/dotfiles/untracked"
if update; then exit 1; fi
[[ ! -e "$pending" && ! -e "$HOME/log" ]]
grep -q 'Dotfiles update failed.*Save local checkout' "$HOME/notifications"
rm "$HOME/dotfiles/untracked"
touch "$HOME/fail"
if update; then exit 1; fi
[[ "$(cat "$pending")" == "$base" && "$(git -C "$HOME/dotfiles" rev-parse HEAD)" == "$target" ]]
grep -q 'Dotfiles update failed.*CLI build failed' "$HOME/notifications"
rm "$HOME/fail"
bash -s -- --update-if-needed < "$installer"
[[ "$(cat "$pending")" == "$base" && "$(cat "$HOME/log")" == $'build\nbuild\nupdate' ]]

grep -q 'Dotfiles updated successfully' "$HOME/notifications"
# The real CLI removes this file after applying the update.
rm "$pending"
bash -s -- --update-if-needed < "$installer"
tail -1 "$HOME/notifications" | grep -q 'Already up to date'
[[ ! -e "$pending" && "$(wc -l < "$HOME/log")" == 3 ]]
flock "$HOME/dotfiles/.git/arch-update.lock" bash -s -- --update-if-needed < "$installer"
tail -1 "$HOME/notifications" | grep -q 'already running'
[[ ! -e "$pending" && "$(wc -l < "$HOME/log")" == 3 ]]

# Exercise the documented curl pipeline without hitting GitHub or the live desktop.
cp "$installer" "$tmp/install.sh"
for option in --skip-mirrors --refresh-mirrors; do
    curl -fsSL "file://$tmp/install.sh" | EXPECTED_UPDATE="update $option" bash -s -- --update "$option"
    rm "$pending"
done
if bash -s -- --update --skip-mirrors --refresh-mirrors < "$installer"; then exit 1; fi
if bash -s -- --skip-mirrors < "$installer"; then exit 1; fi
