#!/usr/bin/env bash
# Build the Rust toolkit and install the CLI for the current user.
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: ./install.sh [--online] [--no-path] [--no-sddm]

Builds the release binary and installs it to ~/.local/bin/arch.
Uses cached Cargo dependencies by default; --online permits dependency downloads.
Adds ~/.local/bin to your Zsh/Bash PATH unless --no-path is given.
Installs and selects the SDDM theme by default (requests sudo; requires Qt 6 SDDM).
Use --no-sddm to install only the CLI. SDDM is not restarted.
Does not install desktop configs or packages. Run without sudo.
EOF
}

offline=(--offline)
setup_path=true
install_sddm=true
for arg in "$@"; do
    case "$arg" in
        --online) offline=() ;;
        --no-path) setup_path=false ;;
        --no-sddm) install_sddm=false ;;
        -h|--help) usage; exit 0 ;;
        *) printf 'Unknown option: %s\n' "$arg" >&2; usage >&2; exit 2 ;;
    esac
done

if (( EUID == 0 )); then
    printf 'Run ./install.sh as your normal user, without sudo.\n' >&2
    exit 1
fi
if ! command -v cargo >/dev/null 2>&1; then
    printf 'Cargo is missing. Install Rust 1.89 or newer first.\n' >&2
    exit 1
fi

repo_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
cd -- "$repo_dir"
printf 'Building Arch (release)...\n'
cargo build --release --locked "${offline[@]}" --target-dir "$repo_dir/target"
binary="$repo_dir/target/release/arch"
if [[ ! -x "$binary" ]]; then
    printf 'Expected native binary at %s; check Cargo target settings.\n' "$binary" >&2
    exit 1
fi
"$binary" install --binary --apply

rc_file=
if "$setup_path"; then
    login_shell="${SHELL:-}"
    case "${login_shell##*/}" in
        zsh) rc_file="${ZDOTDIR:-$HOME}/.zshrc" ;;
        bash) rc_file="$HOME/.bashrc" ;;
    esac
    if [[ -n "$rc_file" ]]; then
        path_line='export PATH="$HOME/.local/bin:$PATH"'
        if [[ ! -f "$rc_file" ]] || ! grep -Fqx -- "$path_line" "$rc_file"; then
            if [[ -e "$rc_file" ]]; then
                backup="$(mktemp "${rc_file}.arch-backup.XXXXXXXX")"
                cp -p -- "$rc_file" "$backup"
                printf 'Shell config backup: %s\n' "$backup"
            fi
            printf '\n# Arch CLI: prefer user-installed executables.\n%s\n' "$path_line" >> "$rc_file"
            printf 'Updated PATH in %s\n' "$rc_file"
        fi
    fi
fi

"$HOME/.local/bin/arch" --version
if "$install_sddm"; then
    printf '\nInstalling the SDDM theme (sudo may request your password)...\n'
    if ! "$HOME/.local/bin/arch" install --sddm --source "$repo_dir/.config/sddm/theme"; then
        printf 'CLI installed, but SDDM theme installation failed.\n' >&2
        printf 'Install the Qt 6 SDDM greeter if missing, then retry: ~/.local/bin/arch install --sddm\n' >&2
        exit 1
    fi
fi
if [[ -t 0 && -t 1 ]]; then
    "$HOME/.local/bin/arch" __ssh-init
fi
printf '\nReady. Open a new terminal, then run: arch --help\n'
