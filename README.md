# Arch / Hyprland dotfiles

A personal Arch desktop with a Lua-based Hyprland configuration, Waybar, Quickshell, SwayNC, Thunar, Ghostty and Zsh. The snapshot was tested with Hyprland 0.57.2.

## Install

Start from an Arch system with working graphics drivers. Run the installer as your normal user in a terminal. It uses `sudo` for system changes.

```sh
sudo pacman -Syu --needed git curl base-devel
if ! command -v cargo >/dev/null; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
  . "$HOME/.cargo/env"
fi

git clone https://github.com/aunggphyo/dotfiles.git
cd dotfiles
cargo run -- --install --dry-run
cargo run -- --install --apply
```

The full install runs a Pacman system upgrade, configures parallel downloads, installs AUR packages with Yay, refreshes the mirrorlist, and enables NetworkManager and Bluetooth. It installs the desktop helper, builds the SwayNC media timeline, applies the configuration, and reloads an active Hyprland session. Login-only startup commands run at the next Hyprland login. See the [package lists](src/packages.rs).

| To | Run |
| --- | --- |
| Choose installation options interactively | `cargo run -- --install` |
| Apply configs when packages and WhiteSur icons are already installed | `cargo run -- --install --config-only --apply` |
| Install packages only | `cargo run -- --install --packages-only --apply` |
| Preview optional developer tools | `cargo run -- --install --development --dry-run` |
| See all installer options | `cargo run -- --install --help` |

For a different display, add `--portable-monitor` to use its preferred mode at scale 1. The saved laptop config uses `eDP-1` at scale 1.2 and sets NVIDIA environment variables. Review the [monitor settings](.config/hypr/user_configs/monitors.lua) and [GPU environment](.config/hypr/lua/env.lua).

Use `--aur-helper paru` for an existing Paru installation. For optional NVM, Bun, Docker and Zed setup, replace `--dry-run` with `--apply` on the development command. This enables Docker and adds your user to the Docker group.

## Desktop controls

- Click the Waybar clock for the calendar. Run `cargo run --release -- --install-calendar` to update it separately, then reload Hyprland and Waybar.
- Use the [workspace overview](.config/quickshell/overview/README.md) to move windows between workspaces or the [window switcher](.config/quickshell/qs_hyprview/README.md) to find a window by title.
- Run `zsh` to try the bundled shell configuration. The full installer sets up Oh My Zsh and deploys the [managed shell config](.config/zsh/.zshrc) to `~/.zshrc`.

## Update and verify

| To | Run |
| --- | --- |
| Capture the active desktop into this repo | `cargo run -- --update` |
| Refresh checksums after editing snapshot files directly | `cargo run -- --seal` |
| Validate bundled configs and scripts | `cargo run -- --check` |
| Run installer and snapshot tests | `cargo test --locked` |
| Test deployment in a temporary home | `cargo run -- --install --config-only --apply --target-home /tmp/dotfiles-preview --portable-monitor` |

Review `git diff` after capture, especially shell commands and Thunar bookmarks. The snapshot includes selected wallpaper and lock-screen assets and prunes previously managed files that are no longer selected.

Configuration deployment backs up replaced files under `~/.local/state/dotfiles/backups/<timestamp>/` with a `restore.json` journal. Rollback covers the snapshot file transaction. Package upgrades and later setup steps are separate. Run `cargo run -- --clean-backups` to preview cleanup. Adding `--apply` deletes the entire dotfiles state directory and runs `cargo clean`.

## Attribution

Desktop scripts and configuration derive from [LinuxBeginnings / Hyprland-Dots](https://github.com/LinuxBeginnings/Hyprland-Dots) and [Arch-Hyprland](https://github.com/LinuxBeginnings/Arch-Hyprland). See the [license](LICENSE) and attribution headers in retained files. Wallpaper rights belong to their respective authors.
