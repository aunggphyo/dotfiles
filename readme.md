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

## Update

Choose **Update Dotfiles** in Desktop settings or click the download icon in Quick Settings. A terminal opens for prompts. Desktop notifications report progress, completion, or why the update stopped. If the checkout is current and no update is pending, the button skips the build.

To rebuild and apply even when already current, run this before pulling manually.

```sh
curl -fsSL https://raw.githubusercontent.com/aunggphyo/dotfiles/main/install.sh | bash -s -- --update
```

The installer saves the current commit, fast-forwards a clean `main` checkout, builds once and runs the new CLI. It validates the snapshot before applying desktop changes. Local text settings take priority on conflicts. Backups are in `~/.local/state/arch/backups`. If a step fails, rerun the same command to reuse the saved commit.

Use `./install.sh --update` from a local checkout. Running `arch update` alone applies the current checkout without fetching or building. Without a saved commit it treats differences from `HEAD` as local edits.

## Display scale

Run `arch display --scale 1.2` to set the focused monitor to 120% and save it in `~/.config/hypr/user_configs/monitors.lua`. Run it even if the live scale is already correct after upgrading from a session-only version. Use `arch display --get` to check the live scale without writing anything.

Updates preserve local edits to this file. Applying a separate saved display profile can override its scale.

## Guides

- [Desktop tools](docs/desktop-tools.md)
- [Clean Manager](docs/cleanup.md)
- [Google Calendar](docs/calendar.md)
- [Lock screen](docs/lockscreen.md)
- [Waybar tooltips](docs/waybar-tooltips.md)
- [Lucide icons](docs/lucide-icons.md)
- [Shared radius system](docs/radius_system.md)
- [License and credits](docs/license-and-credits.md)
