# Arch

**Minimal. Native. Fast.**

A Rust-powered Hyprland desktop toolkit: one `arch` binary and configuration in `.config/`.

## Install

Requires Rust 1.89+, a system linker, GLib/GIO development libraries (`base-devel`, `glib2`, `glib2-devel`), and the Qt 6 SDDM greeter. Run without sudo:

```sh
./install.sh --online
```

Installs `~/.local/bin/arch`, updates shell `PATH`, and installs the SDDM theme (with backups, without restarting SDDM). Omit `--online` for cached builds, or pass `--no-sddm` / `--no-path`. Deploy desktop configs with `arch install --config --apply` (auto-reloads active Hyprland sessions). See [SDDM instructions](.config/sddm/README.md) and [package list](src/install/packages.rs). Set `ARCH_REPO` if the checkout moves.

## Usage

Run `arch --help` for core commands (`settings`, `display`, `brightness`, `volume`, `airplanemode`, `fingerprint`, `install`, `doctor`, `check`, `seal`, `clean`), `arch commands` for registered desktop workflows, and `arch COMMAND --help` for command-specific flags.

### SSH Manager

Open with `Super+C` or `arch rofi-ssh-menu` (Quickshell popup, preloaded at session start). Press `Enter` to connect, or `Right-click` / `Menu` / `Shift+F10` for row actions.

| Action | Shortcut |
| --- | --- |
| Edit selected host | `F2` |
| Add host | `F3` / `Ctrl+N` |
| Lock or unlock vault | `F4` / `Ctrl+L` |
| Duplicate selected host | `F5` / `Ctrl+D` |
| Delete selected host | `F8` / `Ctrl+Delete` |
| Open SSH settings | `F9` / `Ctrl+,` |

Reads `~/.ssh/config` and `Include` files without modifying them, uses a single inline form (default port `22`), and gates the host list behind the vault unlock screen. Settings, host overrides, and XChaCha20-Poly1305/Argon2id encrypted credentials live in `$XDG_DATA_HOME/arch-ssh/hosts-v1.json` (`0600`/`0700`). Enroll new server host keys in OpenSSH before connecting (`StrictHostKeyChecking=yes`).

## Runtime Dependencies

Rust handles JSON, arithmetic, file traversal/locking, config edits, Hyprland IPC, inotify watchers, sysfs brightness, D-Bus/MPRIS, and `rfkill` in-process. External tools used by `arch` workflows:

| Feature | Backend |
| --- | --- |
| Launcher, SSH manager, search, overview, calendar | Quickshell / Qt; GLib/GIO |
| Other interactive menus | Rofi |
| Volume, media, spectrum | `pamixer`, PulseAudio tools, `cava`, PipeWire |
| Network, Bluetooth, fingerprints | NetworkManager, BlueZ, `fprintd` |
| Wallpaper, colors, images | `awww`, Wallust, ImageMagick (`mpvpaper` optional) |
| Display layout, GTK settings | `nwg-displays`, `nwg-look` |
| Screenshots & clipboard | `grim`, `slurp`, `swappy`, `wl-clipboard`, `cliphist` |
| Weather, mirrors, validation | `curl`, `reflector`, `luac`, `zsh` |

## Development

```sh
cargo fmt --check
cargo clippy --offline --locked --all-targets -- -D warnings
cargo test --offline --locked
```

After editing `.config/` files, run `arch seal` and `arch check`.

## License and Credits

[GPL-3.0-or-later](LICENSE.md). Configurations derive from LinuxBeginnings’ [Hyprland-Dots](https://github.com/LinuxBeginnings/Hyprland-Dots) and [Arch-Hyprland](https://github.com/LinuxBeginnings/Arch-Hyprland). Wallpapers belong to their respective authors.
