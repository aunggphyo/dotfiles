# Arch

Minimal. Native. Fast.

A Rust CLI and desktop configuration for Hyprland on Arch Linux.

## Install

Build requirements: Rust 1.89+, `base-devel`, `glib2-devel`, `gtk4`, and `gtk4-layer-shell`.

Run the installer as your normal user. It also installs the Qt 6 SDDM theme unless you pass `--no-sddm`.

```sh
./install.sh --online
```

Open a new terminal and apply the desktop configuration:

```sh
arch install --config --apply
```

Use `arch --help` for CLI options and `arch commands` to list desktop commands.

## Notifications

Nox notifications use the native Rust/GTK4 backend, `arch notifyd`, managed by
`arch-notify.service`. Preferences, styling, and icons live in
`~/.config/nox/notifications/`. Waybar uses `custom/notifications`.
Reload preferences and styling with `arch notify-client -R -rs`.

## SSH Manager

- **OpenSSH keys** stay in their original files, typically under `~/.ssh/` or at an `IdentityFile` path in your SSH configuration.
- **Vault data** lives in `~/.local/share/arch-ssh/hosts-v1.json`, or `$XDG_DATA_HOME/arch-ssh/hosts-v1.json` when `XDG_DATA_HOME` is an absolute path. Saved passwords and imported private keys are encrypted within that file.

## License and credits

[GPL-3.0-or-later](license.md). Desktop configurations derive from LinuxBeginnings’ [Hyprland-Dots](https://github.com/LinuxBeginnings/Hyprland-Dots) and [Arch-Hyprland](https://github.com/LinuxBeginnings/Arch-Hyprland). Wallpapers belong to their respective authors.
