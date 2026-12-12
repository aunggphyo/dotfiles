# Arch

Minimal. Native. Fast.

A Rust CLI and desktop configuration for Hyprland on Arch Linux.

## Install

Run the installer as your normal user. On Arch Linux it checks for
`base-devel`, `glib2-devel`, `gtk4` (4.12+), and `gtk4-layer-shell`, and installs
missing packages with `pacman -S --needed` using the current package databases.
If Rust 1.89+ and Cargo are unavailable, it sets up stable Rust with rustup as
your user.

The installer installs `sudo` and `sddm` if needed for the Qt 6 greeter and
theme. Package installation uses `sudo`, or asks for the root password through
`su` when `sudo` is missing. Theme deployment needs working sudo access. Pass
`--no-sddm` to skip SDDM setup or `--no-path` to skip the shell PATH update.

To install from GitHub, run this with `curl` available. The installer installs
Git if needed:

```sh
curl -fsSL https://raw.githubusercontent.com/aunggphyo/dotfiles/main/install.sh | bash
```

The remote installer shallow-clones `main` into a temporary directory, allows
Cargo to download locked dependencies automatically, and removes the checkout
when it exits. To pass options, end the pipeline with `bash -s -- --no-sddm`.

To install from a local checkout, run:

```sh
./install.sh
```

Local builds use the Cargo cache by default. Run `./install.sh --online` on a
fresh Cargo cache or when dependencies need to be downloaded. Installing
missing system packages or the Rust toolchain can also require network access.

To install the desktop packages and configuration, open a new terminal in your
local checkout. If you used the remote installer, first get a checkout with
`git clone https://github.com/aunggphyo/dotfiles.git` and `cd dotfiles`.

```sh
ARCH_REPO="$PWD" arch install --apply
```

This installs the declared Pacman/AUR packages, enables NetworkManager and
Bluetooth, backs up and deploys the configuration, and installs the running CLI
as `~/.local/bin/arch`. In an active Hyprland session it also reloads Hyprland,
enables/restarts `arch-notify.service`, and restarts Waybar. From a TTY, log in to
Hyprland afterward to start the desktop.

Use `ARCH_REPO="$PWD" arch install --dry-run` to preview the full installation.
If dependencies are already installed, `ARCH_REPO="$PWD" arch install --config --apply`
deploys configuration and the CLI without changing packages. To install the
SDDM theme separately, run `ARCH_REPO="$PWD" arch install --sddm` from the checkout.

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
