#!/usr/bin/env bash
# Build the Rust toolkit and install the CLI for the current user.
set -euo pipefail

usage() {
    cat <<'USAGE'
Usage:
  ./install.sh --update [--skip-mirrors | --refresh-mirrors]
  ./install.sh --update-if-needed [--skip-mirrors | --refresh-mirrors]
  ./install.sh [--online] [--no-path] [--no-sddm]
  curl -fsSL https://raw.githubusercontent.com/aunggphyo/dotfiles/main/install.sh | bash
  curl -fsSL https://raw.githubusercontent.com/aunggphyo/dotfiles/main/install.sh | bash -s -- --update --skip-mirrors

Use --update on an existing checkout to fast-forward main, rebuild once and
apply the desktop with local settings preserved. Rerun --update after a failure.
Updates skip Reflector by default. Use --refresh-mirrors to refresh the mirror list.
Use --update-if-needed to skip an unchanged checkout.
Without --update, builds the release binary and installs it to ~/.local/bin/arch.
Installs missing Arch Linux prerequisites with pacman and bootstraps Rust 1.89+ with rustup.
Remote installs use ~/dotfiles, shallow-cloning it if missing.
Existing checkouts use cached Cargo dependencies by default. Use --online to allow downloads.
Fresh remote clones allow Cargo downloads automatically.
Adds ~/.local/bin to your Zsh/Bash PATH unless --no-path is given.
Installs and selects the Qt 6 SDDM theme unless --no-sddm is given.
Run as your normal user. Only package and SDDM installation request root privileges.
SDDM is not started or restarted.
Desktop packages and configuration are installed separately with arch install.
USAGE
}

require_command() {
    if ! command -v "$1" >/dev/null 2>&1; then
        printf 'Required command missing: %s. %s\n' "$1" "$2" >&2
        exit 1
    fi
}

is_checkout() {
    [[ -f "$1/Cargo.toml" && -f "$1/Cargo.lock" &&
       -f "$1/src/main.rs" && -f "$1/snapshot.json" ]]
}

have_rust() {
    local version
    version="$(RUSTUP_AUTO_INSTALL=0 "$@" rustc --version 2>/dev/null)" &&
        [[ "$version" =~ ^rustc[[:space:]]+([0-9]+)\.([0-9]+)\. ]] &&
        (( BASH_REMATCH[1] > 1 || (BASH_REMATCH[1] == 1 && BASH_REMATCH[2] >= 89) )) &&
        RUSTUP_AUTO_INSTALL=0 "$@" cargo --version >/dev/null 2>&1
}

install_packages() {
    local repo_dir="$1" install_sddm="$2" need_curl="$3" prompt_input="$4"
    command -v pacman >/dev/null 2>&1 || return 0

    local packages=() package
    for package in base-devel glib2-devel gtk3 gtk4 gtk4-layer-shell vte4; do
        if ! pacman -Qq "$package" >/dev/null 2>&1; then
            packages+=("$package")
        elif [[ "$package" == gtk4 ]] && pkg-config --exists gtk4 2>/dev/null &&
            ! pkg-config --exists 'gtk4 >= 4.12'; then
            packages+=(gtk4)
        elif [[ "$package" == vte4 ]] && ! pkg-config --exists 'vte-2.91-gtk4 >= 0.78'; then
            packages+=(vte4)
        fi
    done
    if [[ -z "$repo_dir" ]] && ! command -v git >/dev/null 2>&1; then
        packages+=(git)
    fi
    if "$need_curl" && ! command -v curl >/dev/null 2>&1; then
        packages+=(curl)
    fi
    if "$install_sddm"; then
        command -v sudo >/dev/null 2>&1 || packages+=(sudo)
        command -v sddm-greeter-qt6 >/dev/null 2>&1 || packages+=(sddm)
    fi
    (( ${#packages[@]} )) || return 0

    printf 'Installing system prerequisites: %s\n' "${packages[*]}"
    if command -v sudo >/dev/null 2>&1; then
        sudo pacman -S --needed -- "${packages[@]}" <"$prompt_input"
    else
        require_command su 'Use a root shell to install the listed packages.'
        # Only the fixed package names above are passed to the root shell.
        local IFS=' '
        su -c "exec pacman -S --needed -- ${packages[*]}" <"$prompt_input"
    fi
    hash -r
}

update_notify() {
    notify-send -a Arch -- "$1" "$2" >/dev/null 2>&1 || true
}

update_finished() {
    local code="$1"
    case "$code" in
        0) update_notify 'Dotfiles' "$update_result" ;;
        129|130|143) update_notify 'Dotfiles update cancelled' 'Run the update again to resume.' ;;
        *) update_notify 'Dotfiles update failed' "$update_stage" ;;
    esac
}

prepare_update() {
    local repo="$1" state="$HOME/.local/state/arch" pending head target base changes
    pending="$state/update-base"
    if [[ -z "$repo" || ! -e "$repo/.git" || "$(git -C "$repo" branch --show-current)" != main ]]; then
        printf 'Update requires an existing main checkout. Run the installer first.\n' >&2
        exit 1
    fi
    update_stage='Could not lock the dotfiles checkout.'
    local git_dir
    git_dir="$(git -C "$repo" rev-parse --absolute-git-dir)"
    exec 9>"$git_dir/arch-update.lock"
    if ! flock -n 9; then
        update_result='An update is already running.'
        exit 0
    fi
    update_stage='Save local checkout changes before updating.'
    changes="$(git -C "$repo" status --porcelain --untracked-files=normal)"
    if [[ -n "$changes" ]]; then
        printf 'Save local checkout changes before updating %s.\n' "$repo" >&2
        exit 1
    fi
    update_stage='Could not fetch origin/main. Check your connection and Git access.'
    git -C "$repo" fetch origin refs/heads/main:refs/remotes/origin/main </dev/null
    head="$(git -C "$repo" rev-parse HEAD)"
    target="$(git -C "$repo" rev-parse refs/remotes/origin/main)"
    update_stage='Local main is ahead of or diverged from origin/main.'
    if ! git -C "$repo" merge-base --is-ancestor "$head" "$target"; then
        printf 'Local main is ahead of or diverged from origin/main.\n' >&2
        exit 1
    fi
    update_stage='Unable to save or recover the previous dotfiles revision.'
    if [[ -L "$HOME/.local" || -L "$HOME/.local/state" || -L "$state" || -L "$pending" ]]; then
        printf 'Refusing a symlink in the update state path.\n' >&2
        exit 1
    fi
    if "$if_needed" && [[ "$head" == "$target" && ! -e "$pending" ]]; then
        update_result='Already up to date.'
        exit 0
    fi
    mkdir -p -- "$state"
    if [[ -e "$pending" ]]; then
        [[ -f "$pending" ]] || exit 1
        base="$(<"$pending")"
        if [[ ! "$base" =~ ^([a-f0-9]{40}|[a-f0-9]{64})$ ]] ||
            ! git -C "$repo" merge-base --is-ancestor "$base" "$head"; then
            printf 'Invalid saved update base for %s.\n' "$repo" >&2
            exit 1
        fi
    else
        (set -C; printf '%s' "$head" > "$pending")
    fi
    update_stage='Could not fast-forward the dotfiles checkout.'
    git -C "$repo" merge --ff-only --no-overwrite-ignore "$target" </dev/null
}

main() {
    local offline=(--offline) mirror_args=()
    local update=false if_needed=false setup_path=true install_sddm=true arg
    for arg in "$@"; do
        case "$arg" in
            --update-if-needed) if_needed=true ;&
            --update) update=true; install_sddm=false; offline=() ;;
            --skip-mirrors|--refresh-mirrors)
                if (( ${#mirror_args[@]} )); then
                    printf 'Choose one mirror option.\n' >&2
                    exit 2
                fi
                mirror_args=("$arg") ;;
            --online) offline=() ;;
            --no-path) setup_path=false ;;
            --no-sddm) install_sddm=false ;;
            -h|--help) usage; exit 0 ;;
            *) printf 'Unknown option: %s\n' "$arg" >&2; usage >&2; exit 2 ;;
        esac
    done

    if (( ${#mirror_args[@]} )) && ! "$update"; then
        printf 'Mirror options require --update or --update-if-needed.\n' >&2
        exit 2
    fi
    if "$update"; then
        update_stage='An existing dotfiles checkout on main is required.'
        update_result='Dotfiles updated successfully.'
        trap 'update_finished "$?"' EXIT
        trap 'exit 129' HUP
        trap 'exit 130' INT
        trap 'exit 143' TERM
        update_notify 'Dotfiles' 'Checking for updates…'
    fi
    if (( EUID == 0 )); then
        printf 'Run the installer as your normal user, without sudo.\n' >&2
        exit 1
    fi

    local repo_dir= script_dir prompt_input=/dev/null
    local remote_checkout="$HOME/dotfiles"
    if ( : </dev/tty ) 2>/dev/null; then
        prompt_input=/dev/tty
    fi
    if [[ -n "${BASH_SOURCE[0]:-}" && -f "${BASH_SOURCE[0]}" ]]; then
        script_dir="$(cd -P -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
        if is_checkout "$script_dir"; then
            repo_dir="$script_dir"
        fi
    fi
    if [[ -z "$repo_dir" ]]; then
        if is_checkout "$remote_checkout"; then
            repo_dir="$remote_checkout"
            printf 'Using existing checkout at %s\n' "$repo_dir"
        elif [[ -e "$remote_checkout" || -L "$remote_checkout" ]]; then
            printf 'Cannot use %s: it exists and is missing the project build files.\n' "$remote_checkout" >&2
            exit 1
        fi
    fi

    if "$update"; then
        require_command git 'Install Git before updating.'
        prepare_update "$repo_dir"
        update_stage='Could not prepare build dependencies.'
    fi

    local cargo_bin="${CARGO_HOME:-$HOME/.cargo}/bin" need_curl=false cargo_command=(cargo)
    if ! have_rust; then
        if [[ -x "$cargo_bin/rustup" ]]; then
            export PATH="$cargo_bin:$PATH"
        elif ! command -v rustup >/dev/null 2>&1; then
            need_curl=true
        fi
    fi
    install_packages "$repo_dir" "$install_sddm" "$need_curl" "$prompt_input"

    if [[ -z "$repo_dir" ]]; then
        require_command git 'Install Git to clone the repository.'
    fi
    require_command cc 'Install base-devel.'
    require_command pkg-config 'Install base-devel.'
    if ! pkg-config --exists gio-2.0 gtk+-3.0 'gtk4 >= 4.12' 'gtk4-layer-shell-0 >= 1' 'vte-2.91-gtk4 >= 0.78'; then
        printf 'Missing build libraries. Install glib2-devel, gtk3, gtk4 (4.12 or newer), gtk4-layer-shell, and vte4 (0.78 or newer).\n' >&2
        exit 1
    fi
    if "$install_sddm"; then
        require_command sudo 'Install sudo or pass --no-sddm.'
        require_command sddm-greeter-qt6 'Install the Qt 6 SDDM greeter or pass --no-sddm.'
    fi

    if ! have_rust; then
        if "$need_curl"; then
            require_command curl 'Install curl to download rustup.'
            printf 'Installing Rust with rustup...\n'
            curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs |
                sh -s -- -y --profile minimal --default-toolchain stable --no-modify-path
            export PATH="$cargo_bin:$PATH"
        elif ! have_rust rustup run stable; then
            printf 'Installing the stable Rust toolchain...\n'
            rustup toolchain install stable --profile minimal </dev/null
        fi
        if ! have_rust rustup run stable; then
            printf 'Rust 1.89 or newer and Cargo are required. Check the rustup installation.\n' >&2
            exit 1
        fi
        cargo_command=(rustup run stable cargo)
    fi

    if [[ -z "$repo_dir" ]]; then
        # Stage beside the destination so an interrupted clone leaves it available for retry.
        temp_dir="$(mktemp -d "$HOME/.arch-install.XXXXXXXX")"
        trap 'rm -rf -- "$temp_dir"' EXIT
        trap 'exit 129' HUP
        trap 'exit 130' INT
        trap 'exit 143' TERM
        printf 'Cloning the Arch repository to %s...\n' "$remote_checkout"
        git clone --depth 1 --branch main -- https://github.com/aunggphyo/dotfiles.git "$temp_dir/dotfiles" </dev/null
        if ! is_checkout "$temp_dir/dotfiles"; then
            printf 'The downloaded repository is missing build files.\n' >&2
            exit 1
        fi
        if mv -T --no-clobber -- "$temp_dir/dotfiles" "$remote_checkout" &&
            [[ ! -d "$temp_dir/dotfiles" ]]; then
            offline=()
        fi
        if ! is_checkout "$remote_checkout"; then
            printf 'Could not place the checkout at %s.\n' "$remote_checkout" >&2
            exit 1
        fi
        repo_dir="$remote_checkout"
    fi

    update_stage='CLI build failed. Run the update again after fixing the build.'
    printf 'Building Arch (release)...\n'
    (cd -- "$repo_dir" && "${cargo_command[@]}" build --release --locked "${offline[@]}" --target-dir "$repo_dir/target") </dev/null
    local binary="$repo_dir/target/release/arch"
    if [[ ! -x "$binary" ]]; then
        printf 'Expected native binary at %s; check Cargo target settings.\n' "$binary" >&2
        exit 1
    fi
    if "$update"; then
        # The desktop installer deploys this executable with the configuration.
        update_stage='Desktop update failed during validation or installation. Run the update again to resume.'
        # Keep the lock in this shell, never in the desktop processes it launches.
        ARCH_REPO="$repo_dir" "$binary" update "${mirror_args[@]}" 9>&- <"$prompt_input"
        return
    fi
    "$binary" install --binary --apply </dev/null

    local login_shell="${SHELL:-}" rc_file= path_line backup
    if "$setup_path"; then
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

    local installed="$HOME/.local/bin/arch"
    "$installed" --version
    if "$install_sddm"; then
        printf '\nInstalling the SDDM theme (sudo may request your password)...\n'
        if ! "$installed" install --sddm --source "$repo_dir/.config/sddm/theme" <"$prompt_input"; then
            printf 'CLI installed, but SDDM theme installation failed. Fix the reported issue and rerun the installer.\n' >&2
            exit 1
        fi
    fi
    if [[ "$prompt_input" == /dev/tty ]]; then
        "$installed" __ssh-init </dev/tty >/dev/tty
    elif [[ -t 0 && -t 1 ]]; then
        "$installed" __ssh-init
    fi
    printf '\nReady. Open a new terminal, then run: arch --help\n'
}

main "$@"
