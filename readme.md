<p align="center">
  <img src="assets/logo.png" alt="Arch logo" width="200">
</p>

# Arch

A Rust CLI and desktop configuration for Hyprland on Arch Linux.

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/aunggphyo/dotfiles/main/install.sh | bash
```

The installer clones into `~/dotfiles` and installs the CLI. Open a new terminal to deploy the desktop.

```sh
arch install --apply
```

Deployment backs up your configuration, installs packages, and enables NetworkManager and Bluetooth. For configuration only, use `arch install --config --apply`.

Run `arch --help` to see available commands and options.

## Guides

- [Desktop tools](docs/desktop-tools.md)
- [Clean Manager](docs/cleanup.md)
- [Google Calendar](docs/calendar.md)
- [Lock screen](docs/lockscreen.md)
- [Waybar tooltips](docs/waybar-tooltips.md)
- [Lucide icons](docs/lucide-icons.md)
- [Shared radius system](docs/radius_system.md)
- [License and credits](docs/license-and-credits.md)
