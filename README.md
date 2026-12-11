# Arch

A Rust CLI and desktop configuration for Hyprland on Arch Linux.

## Install

Build requirements are Rust 1.89+, `base-devel`, `glib2`, and `glib2-devel`. Run the installer as your normal user.

```sh
./install.sh --online
```

The installer places `arch` in `~/.local/bin`, updates your Bash or Zsh PATH, and installs the Qt 6 SDDM theme. Use `--no-sddm` to skip the theme, `--no-path` to keep your shell configuration, or omit `--online` to build from cached dependencies.

Open a new terminal and run `arch install --config --apply` to deploy the desktop configuration. Set `ARCH_REPO` if you move the checkout. See the [desktop package list](src/install/packages.rs) and [SDDM setup](.config/sddm/README.md).

## Usage

Run `arch --help` for core commands, `arch commands` for desktop workflows, and `arch COMMAND --help` for options such as `arch mirrors --help`.

### SSH manager

Press **Super+C** or run `arch rofi-ssh-menu`. Unlock the vault, search for a host, and press **Enter** to connect. Right-click a host or press **Shift+F10** for its actions.

| Add | Edit | Duplicate | Delete | Lock / unlock | Settings |
| --- | --- | --- | --- | --- | --- |
| F3 | F2 | F5 | F8 | F4 | F9 |

The manager reads aliases from `~/.ssh/config` and its includes. Host edits and settings live in `$XDG_DATA_HOME/arch-ssh/hosts-v1.json` (default data home `~/.local/share`). The vault encrypts credentials with XChaCha20-Poly1305 using a key derived with Argon2id. Verify and enroll each new server’s host key in OpenSSH before connecting.

## Development

```sh
cargo fmt --check
cargo clippy --offline --locked --all-targets -- -D warnings
cargo test --offline --locked
```

After editing tracked configuration under `.config/`, run `arch seal` followed by `arch check`.

## License and credits

[GPL-3.0-or-later](LICENSE.md). Desktop configurations derive from LinuxBeginnings’ [Hyprland-Dots](https://github.com/LinuxBeginnings/Hyprland-Dots) and [Arch-Hyprland](https://github.com/LinuxBeginnings/Arch-Hyprland). Wallpapers belong to their respective authors.
