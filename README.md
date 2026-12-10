# Arch

**Minimal. Native. Fast.**

A Rust CLI for this Arch Linux / Hyprland desktop. Desktop workflows run through
one `arch` binary, with configuration in `.config/`.

## Install

Requires Rust 1.89+, a system linker, GLib/GIO development libraries
(`base-devel`, `glib2`, `glib2-devel` on Arch), and the Qt 6 SDDM greeter.
Run as your normal user:

```sh
./install.sh --online
```

Builds the release binary, installs `~/.local/bin/arch`, configures Zsh/Bash PATH,
and installs/selects the SDDM theme with sudo. Existing files are backed up;
SDDM is not restarted. Open a new terminal to use `arch` from any directory.

- Omit `--online` to build using cached dependencies.
- Add `--no-sddm` to skip the theme, or `--no-path` to skip shell configuration.
- Desktop configuration and package installation are separate actions.

## Use

```sh
arch --help
arch commands
arch airplanemode --toggle       # Wi-Fi only
arch touchpad --toggle
arch brightness --inc
arch volume --toggle
arch wallpaperselect
arch screenshot --area
arch install sddm --dry-run
arch install --config-only --dry-run
arch install --config-only --apply
```

Use `arch COMMAND --help` for options. Desktop tools such as `hyprctl`, `rofi`,
`rfkill`, `brightnessctl`, and `pamixer` are still required for their actions.
See [SDDM instructions](.config/sddm/README.md) and [package list](src/install/packages.rs).
Repository commands use the build-time checkout; set `ARCH_REPO` if it moves.

## Development

```sh
cargo build --release --offline --locked
cargo fmt --check
cargo clippy --offline --locked --all-targets -- -D warnings
cargo test --offline --locked
cargo run --offline --locked -- check
```

After editing managed configs, run `arch seal` then `arch check`.
`arch update` imports the active desktop and replaces the managed snapshot;
review the diff afterward. Runtime workflows live in `src/workflows/`.

## License and credits

[GPL-3.0-or-later](LICENSE) · [Full license](LICENSES/GPL-3.0-or-later.txt).
Desktop configurations derive from LinuxBeginnings’
[Hyprland-Dots](https://github.com/LinuxBeginnings/Hyprland-Dots) and
[Arch-Hyprland](https://github.com/LinuxBeginnings/Arch-Hyprland).
Wallpapers belong to their respective authors.
