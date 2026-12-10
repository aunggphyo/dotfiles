# Arch / Hyprland dotfiles

Personal Arch Linux desktop with Hyprland, Waybar, Quickshell, SwayNC, Thunar, Ghostty and Zsh. Tested with Hyprland 0.57.2.

## Prerequisites

Start with Arch Linux, working graphics drivers, Git, curl and `base-devel`. If Cargo is missing, install Rust as your normal user and load Cargo into the current shell.

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
. "$HOME/.cargo/env"
```

## Install

Run as your normal user. The full install uses `sudo` to upgrade the system, install packages, and enable NetworkManager and Bluetooth. Docker, Compose, Buildx, NVM, Bun, and Zed are included in the standard package list.

```sh
git clone https://github.com/aunggphyo/dotfiles.git
cd dotfiles
cargo run -- --install --dry-run
cargo run -- --install --apply
```

On another display, add `--portable-monitor` to use its preferred mode at scale 1. The saved laptop profile uses `eDP-1` at scale 1.2 and includes NVIDIA settings. [Monitor configuration](.config/hypr/user_configs/monitors.lua) · [GPU environment](.config/hypr/lua/env.lua)

Run `cargo run -- --install --help` for config-only and packages-only options. Replaced configuration files are backed up under `~/.local/state/dotfiles/backups/`. [Package list](src/install/packages.rs)

## Maintain

| Task                                                | Command                                  |
| --------------------------------------------------- | ---------------------------------------- |
| Capture the active desktop, then review the changes | `cargo run -- --update`, then `git diff` |
| Refresh checksums after editing snapshot files      | `cargo run -- --seal`                    |
| Validate configs and scripts                        | `cargo run -- --check`                   |
| Run tests                                           | `cargo test --locked`                    |

## Attribution

Desktop scripts and configuration derive from LinuxBeginnings’ Hyprland projects. Wallpapers belong to their respective authors. [Hyprland-Dots](https://github.com/LinuxBeginnings/Hyprland-Dots) · [Arch-Hyprland](https://github.com/LinuxBeginnings/Arch-Hyprland) · [License](LICENSE)
