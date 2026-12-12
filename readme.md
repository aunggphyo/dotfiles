# Arch

Minimal. Native. Fast.

A Rust CLI and desktop configuration for Hyprland on Arch Linux.

## Install

Build requirements: Rust 1.89+, `base-devel`, `glib2-devel`, `gtk4`, and `gtk4-layer-shell`.

Run the installer as your normal user. It also installs the Qt 6 SDDM theme unless you pass `--no-sddm`.

```sh
./install.sh --online
```

Open a new terminal and install the desktop packages and configuration:

```sh
arch install --apply
```

This installs the declared Pacman/AUR packages, enables NetworkManager and
Bluetooth, backs up and deploys the configuration, and installs the running CLI
as `~/.local/bin/arch`. In an active Hyprland session it also reloads Hyprland,
enables/restarts `arch-notify.service`, and restarts Waybar. From a TTY, log in to
Hyprland afterward to start the desktop.

Use `arch install --dry-run` to preview the full installation. If dependencies
are already installed, `arch install --config --apply` deploys configuration and
the CLI without changing packages. SDDM theme installation is handled by
`./install.sh` or separately by `arch install --sddm`.

After changing Rust source, rebuild/install the CLI with
`./install.sh --no-sddm` before applying configuration; `arch install` deploys
the binary that is running and does not compile Rust source.

Use `arch --help` for CLI options and `arch commands` to list desktop commands.

## System monitor

Run `arch top` to view system resources and manage grouped applications. On
Hyprland, the process table shows workspace IDs and can focus existing windows.
Open **Arch System Monitor** from the launcher or the graph button in Quick Settings. Press
F2 to change the layout and save preferences. See the [system monitor
guide](docs/arch-top.md) for controls, metric definitions, and hardware support.

## Notifications

Notifications use the native Rust/GTK4 backend, `arch notifyd`, managed by
`arch-notify.service`. Preferences, styling, and icons live in
`~/.config/arch/notifications/`. Waybar uses `custom/notifications`.
Reload preferences and styling with `arch notify-client -R -rs`.
`arch install --apply` migrates the former notification directory with a backup,
preserving extra local files. Until then, the old location remains readable.

## SSH Manager

- **OpenSSH keys** stay in their original files, typically under `~/.ssh/` or at an `IdentityFile` path in your SSH configuration.
- **Vault data** lives in `~/.local/share/arch-ssh/hosts-v1.json`, or `$XDG_DATA_HOME/arch-ssh/hosts-v1.json` when `XDG_DATA_HOME` is an absolute path. Saved passwords and imported private keys are encrypted within that file.

## Documentation

- [Shared radius system](docs/radius_system.md)
- [Lucide icon registry, generation and deployment](docs/lucide-icons.md)
- [Native lock screen](docs/lockscreen.md)
- [Waybar tooltip integration](docs/waybar-tooltips.md)

## License and credits

[GPL-3.0-or-later](license.md). Desktop configurations derive from LinuxBeginnings’ [Hyprland-Dots](https://github.com/LinuxBeginnings/Hyprland-Dots) and [Arch-Hyprland](https://github.com/LinuxBeginnings/Arch-Hyprland). Wallpapers belong to their respective authors.
