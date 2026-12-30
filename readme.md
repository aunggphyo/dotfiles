<p align="center">
  <img src="assets/logo.png" alt="Arch logo" width="200">
</p>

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

On the live system, `arch install --apply` also installs the USB audio module workaround at `/etc/modprobe.d/usb-audio.conf`. An existing file is preserved unless `--overwrite` is used. Reboot after applying it so the module loads with the option.

Run `arch install --config --dry-run` to list changes and retained local files. Apply skips identical files and preserves local settings. It uses the Git revision recorded in `~/.local/state/arch/install-base` to merge upstream edits, keeping local values on conflicts. Without a known base, differing settings stay local.

Use `arch install --config --apply --overwrite` to replace existing managed configuration files with the repository versions. Replaced files are backed up under `~/.local/state/arch/backups`. Use `--dry-run --overwrite` to preview the replacements. The existing `--force` flag is an alias for `--overwrite`. Use `--portable-monitor` to override just the monitor configuration.

Google Chrome is the default browser for web links and HTML files on Hyprland.

Use `arch install --apply --skip-mirrors` to skip the Reflector refresh, or choose the skip option in the full installation menu. Package setup still seeds an unconfigured mirror list.

Run `arch --help` to see available commands and options.

## Apply changes from the checkout

Edit the files in this checkout first. Keep wallpaper images in `assets/wallpapers/`
and use relative links from `.config/hypr/rofi/`. The installer deploys separate
copies to `~/Pictures/wallpapers/`. Avoid hard links between the checkout and
your live desktop.

```sh
cargo build --release --locked
target/release/arch snapshot
target/release/arch check
target/release/arch install --config --dry-run
target/release/arch install --config --apply
```

`arch snapshot` builds the manifest from the checkout. Use `arch capture` only
when you intend to import settings from a desktop.

## Update

Choose **Update Dotfiles** in Desktop settings or click the download icon in Quick Settings. A terminal opens for prompts. Desktop notifications report progress, completion, or why the update stopped. If the checkout is current and no update is pending, the button skips the build.

To rebuild and apply even when already current, run this before pulling manually.

```sh
curl -fsSL https://raw.githubusercontent.com/aunggphyo/dotfiles/main/install.sh | bash -s -- --update --skip-mirrors
```

Updates skip Reflector by default, including updates started from Quick Settings. The curl example makes this explicit with `--skip-mirrors`. Replace it with `--refresh-mirrors` to run Reflector. To refresh mirrors during an update, use `./install.sh --update --refresh-mirrors` or `arch update --refresh-mirrors`.

The installer saves the current commit, fast-forwards a clean `main` checkout, builds once and runs the new CLI. It validates the snapshot before applying desktop changes. Local text settings take priority on conflicts. Backups are in `~/.local/state/arch/backups`. If a step fails, rerun the same command to reuse the saved commit.

Use `./install.sh --update` from a local checkout. Running `arch update` alone applies the current checkout without fetching or building. Without a saved commit it treats differences from `HEAD` as local edits.

## Ghostty

Ghostty is the default terminal. Use `Super+Return` for a new window and `Super+Shift+Return` for the dropdown terminal. The terminal configuration and `Alt+S` shortcuts live in [Ghostty config](.config/ghostty/config).

## Guides

- [Desktop tools](docs/desktop-tools.md)
- [Cleanup CLI](docs/cleanup.md)
- [Calendar](docs/calendar.md)
- [Lock screen](docs/lockscreen.md)
- [Waybar tooltips](docs/waybar-tooltips.md)
- [Lucide icons](docs/lucide-icons.md)
- [Shared radius system](docs/radius_system.md)
- [License and credits](docs/license-and-credits.md)
