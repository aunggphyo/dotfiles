# Arch

**Minimal. Native. Fast.**

A Rust-powered Hyprland desktop toolkit: one `arch` binary and configuration in `.config/`.

## Install

Requires Rust 1.89+, a system linker, GLib/GIO development libraries
(`base-devel`, `glib2`, `glib2-devel` on Arch), and the Qt 6 SDDM greeter.
Run without sudo:

```sh
./install.sh --online
```

Builds and installs `~/.local/bin/arch`, sets Zsh/Bash PATH, and installs the SDDM
theme with sudo. Existing files are backed up; SDDM is not restarted.
Open a new terminal, then run `arch --help`.

Omit `--online` for cached dependencies. Use `--no-sddm` to skip the theme or
`--no-path` to skip shell configuration. Desktop configs and packages are installed separately.

Apply the saved desktop configuration with `arch install --config --apply`.
In an active Hyprland session, this reloads Hyprland automatically after copying
configuration, before applying icon and file manager integrations. Dry runs and
installations into another home do not reload the current desktop.

See [SDDM instructions](.config/sddm/README.md) and [package list](src/install/packages.rs).
Desktop actions require their supporting tools. Set `ARCH_REPO` if the checkout moves.

## Fingerprints

Use `arch fingerprint --register --finger right-index-finger` to register a finger,
`arch fingerprint --list` to list registrations, and `arch fingerprint --verify` to
test the reader. Remove one with `arch fingerprint --delete --finger right-index-finger`,
or all registrations for your user with `arch fingerprint --delete --all`.
`arch fingerprint --fingers` lists finger names; `--user NAME` selects another account
subject to fprintd authorization. Requires `fprintd` and a supported reader.
These commands do not change PAM authentication settings.

## Development

```sh
cargo fmt --check
cargo clippy --offline --locked --all-targets -- -D warnings
cargo test --offline --locked
```

After managed config edits, run `arch seal` and `arch check`.

## License and credits

[GPL-3.0-or-later](LICENSE). Configurations derive from LinuxBeginnings’
[Hyprland-Dots](https://github.com/LinuxBeginnings/Hyprland-Dots) and
[Arch-Hyprland](https://github.com/LinuxBeginnings/Arch-Hyprland).
Wallpapers belong to their respective authors.
