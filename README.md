# Personal Arch / Hyprland dotfiles

The active desktop configuration from this machine, packaged with a small Arch
installer inspired by `Arch-Hyprland`. The installer is new;
the retained desktop scripts come from KoolDots / LinuxBeginnings and preserve
their original attribution. This repository does not run the upstream installer.

## Prerequisites

- An installed Arch Linux system with graphics drivers that work with Hyprland.
  Run the installer from your normal user account. Full desktop installation
  requires `sudo` access for Pacman.
- Git, Rust installed through rustup (which provides Cargo), `base-devel` for the linker
  and build tools, plus `glib2`, `gtk4`, and `gtk4-layer-shell` for the native
  desktop helper.
- Internet access for the initial clone and Cargo dependency download. Full
  installation also downloads packages from the Arch repositories and AUR, and
  fetches the WhiteSur icons. The installer can bootstrap Yay. Install Paru
  beforehand if you choose `--aur-helper paru`.
- For `--config-only`, have the desktop packages and WhiteSur icons installed
  already. The package lists are in [`src/packages.rs`](src/packages.rs). This
  snapshot was tested with **Hyprland 0.57.2 using the Lua configuration API**.

Install the build prerequisites before running Cargo:

```sh
sudo pacman -Syu --needed git curl base-devel glib2 gtk4 gtk4-layer-shell iso-codes
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
. "$HOME/.cargo/env"
```

## Install

Run `cargo run -- --install` in a terminal for the installer menu. It offers a
preview, full desktop install, package installation, and configuration-only
installation. You can also explicitly use `cargo run -- --install --interactive`.
The menu confirms before applying. Noninteractive runs without
install options remain preview-only. The flags below work without the menu.

Cargo requires the `--` separator before application arguments: use
`cargo run -- --install`, not `cargo run --install`.

| Command | Action |
| --- | --- |
| `cargo run -- --install` | Open the installer menu in a terminal |
| `cargo run -- --install --apply` | Install required packages, icons and configuration |
| `cargo run -- --install --config-only --apply` | Install configuration and the desktop helper |
| `cargo run -- --install --packages-only --apply` | Install required packages only |
| `cargo run -- --update` | Back up active desktop configuration into this repo |
| `cargo run -- --clean-backups` | Preview cleanup of the entire `~/.local/state/dotfiles` directory and Cargo build artifacts |
| `cargo run -- --clean-backups --apply` | Delete the entire `~/.local/state/dotfiles` directory and run `cargo clean` for this project |
| `cargo run -- --seal` | Refresh integrity records after editing snapshot files |
| `cargo run -- --help` | Show available commands |

Cargo builds and runs the Rust installer. Applying the configuration also
installs `~/.local/bin/dotfiles-desktop`. The bundled helpers use GIO for desktop
entries, curl for weather, and ImageMagick for wallpaper rendering. Add
`--locked` before the Cargo separator to use the versions in `Cargo.lock`.

```sh
git clone https://github.com/aunggphyo/dotfiles.git
cd dotfiles
cargo run -- --install --dry-run
```

After reviewing the preview, install all required packages, icons and configuration:

```sh
cargo run -- --install --apply
```

Yay is the default: the installer reuses it when it is in `PATH`. If it is missing,
it installs `git` and `base-devel`, clones `https://aur.archlinux.org/yay.git` into
a temporary directory under your home, and runs `makepkg -si` as your normal user,
following [Yay's source installation instructions](https://github.com/Jguer/yay#installation).
The temporary checkout is removed afterward; a failed build stops installation.
`--dry-run` previews the package list without downloading or installing.
Use `--aur-helper paru` to use an already installed Paru instead.
Pacman, makepkg, and the AUR helper retain their normal prompts. Official packages
are installed with a full system upgrade (`pacman -Syu --needed`).

Full and package-only installations first set `ParallelDownloads = 10` in the
host's `/etc/pacman.conf`. They preserve other settings and configured mirror
lists. A missing, empty, or fully commented mirrorlist is seeded from
`.config/pacman/mirrorlist`. After package installation, the full
`cargo run -- --install --apply` workflow runs the mirror update command below.
Pacman and Yay use the resulting mirrorlist.

To update mirrors manually, run this from the repository root:

```sh
sudo ./.config/pacman/UpdateMirrors.sh
```

Reflector selects the latest 20 HTTPS candidates from Japan, Taiwan, Singapore
and South Korea and sorts them by measured download rate. The script validates
and deduplicates the result, backs up the current file alongside it as
`mirrorlist.bak.*`, and atomically installs the new list. Installation also
backs up a changed Pacman configuration as `pacman.conf.bak.*`.

If packages and icons are already installed:

```sh
cargo run -- --install --config-only --apply
```

For another monitor/machine, use `--portable-monitor` to install a preferred-mode,
scale-1 fallback instead of this laptop's saved `eDP-1`, scale-1.2 configuration.
Review `.config/hypr/UserConfigs/monitors.lua`, `user_laptops.lua` and
`.config/hypr/lua/env.lua` before first login: the saved environment includes
NVIDIA variables from the original setup. Select drivers appropriate to your GPU.

The full `--apply` installer enables and starts `NetworkManager.service` and
`bluetooth.service` after installing their packages. Configuration-only mode
assumes those system services are already enabled. Log out and select Hyprland
after applying the desktop configuration.

The installer does not replace a display manager, change your login shell,
restart your desktop, or run package removal commands. If you don't use a login
manager, start Hyprland with the session launcher provided by your installed
Hyprland package.

## Included

The clock opens a compact horizontal calendar with date selection, month navigation,
and outside-click dismissal. The normal `cargo run -- --install` flow includes
the calendar UI, Rust helper, clock binding, and styling when installing the full
desktop or configuration. No separate calendar install is needed.
Left-click the clock to open or close it; click outside or press Escape to close.
Use the arrows to browse months and select a date. Right-click keeps Waybar's
alternate clock format. To update the calendar alone, run
`cargo run --release -- --install-calendar`, then reload Hyprland and Waybar.
The popup uses Quickshell 0.3.2 or later. Its UI is in
`.config/quickshell/waybar-calendar/shell.qml`; installer templates are in
`.config/waybar-calendar/`.

- The active Lua configuration, keybindings, monitor settings and required helpers.
- The Waybar layout and stylesheet at `hypr/waybar/config` and
  `hypr/waybar/style.css`, including clock seconds and disabled brightness/app drawer.
- Only module definitions referenced by the active Waybar layout and groups.
- The Rofi launcher stylesheet at `hypr/rofi/style.rasi`, plus menus used by active
  keybindings.
- Quickshell overview and hyprview, SwayNC, Hypridle, Hyprlock, Wlogout and Cava.
- Only the power-menu icons referenced by the active Wlogout stylesheet.
- Ghostty configuration, Fcitx5, and GTK/Qt appearance settings.
- Only wallpapers currently selected by the saved wallpaper symlinks.
- Zed settings, keybindings and custom themes, with normal installation backups.

Hyprlock uses the Eclipse design in `.config/hypr/hyprlock.conf`, with its
background, profile avatar and outline controls stored in `assets/hyprlock/` and installed
to `~/.config/hypr/lock-assets/`.
These assets are installed and backed up with the configuration. The composition
targets 1920×1080 and uses JetBrainsMono Nerd Font, a live 12-hour clock with seconds and AM/PM, and a static
1.5px graphite password outline. A pre-rendered blurred
wallpaper sample beneath the translucent charcoal field simulates input-only blur
for the 1920×1080 composition; it is not live backdrop blur and may not align at
other resolutions. The wallpaper itself stays sharp. Password input remains masked. Changes appear on the next lock.

The snapshot excludes old backups, alternate theme/layout collections, the
upstream installer binary, package caches, browsing data, SSH keys and developer
tool credentials. The managed `.zshrc` is included; other shell startup files,
history and `.zshrc.local` are excluded. The managed `.zshrc` is based on the local
shell configuration, with selected development-tool paths retained; it does
not currently source `.zshrc.local`.

Full installation installs Zsh and clones [Oh My Zsh](https://github.com/ohmyzsh/ohmyzsh)
into `~/.oh-my-zsh`, reusing an existing installation without replacing custom
plugins or themes. The installer copies `.config/zsh/.zshrc` from this repository
to `~/.zshrc`. This configuration selects `agnosterzak`, enables the Git,
Arch Linux, autosuggestions and syntax-highlighting plugins, and initializes
Starship. It also configures Pokémon/Fastfetch output, lsd aliases, FZF bindings,
history and local development tools.

An existing `.zshrc` receives the normal configuration backup. `--update`
captures `~/.zshrc` back into `.config/zsh/.zshrc`. Configuration-only installation
deploys this file without installing its shell plugins, theme or CLI dependencies.
Package-only installation installs Zsh without changing shell configuration.

Run `zsh` to try the shell. To make it your login shell, run `chsh -s "$(command -v zsh)"`
and log out and back in. The installer does not change your login shell.

### Development tools

The normal `cargo run -- --install` command does not install development tools.
To preview optional development tools on Arch Linux, run:

```sh
cargo run -- --install --development --dry-run
```

To install them, run:

```sh
cargo run -- --install --development --apply
```

The script installs NVM 0.41.0, Bun, Docker with Compose and Buildx, and Zed.
NVM, Bun, and Zed use their upstream install scripts; Docker packages are
installed with `pacman`. After Docker installs successfully, the installer enables
and starts `docker.service` and adds your user to the `docker` group. Log out and
back in to use Docker without sudo. Restart the shell after setup so NVM and Bun are
available. Zed is an optional IDE and is not part of the desktop package list.

The `OFFICIAL` and `AUR` arrays in `src/packages.rs` list packages used by the core
desktop and controls. Optional application launchers and fallback branches in
upstream scripts do not cause every possible application to be installed.

The package list was compared with Arch-Hyprland commit
[`47ee57b`](https://github.com/LinuxBeginnings/Arch-Hyprland/tree/47ee57b6af85af27eeaba262381d62ff1dea62d9/install-scripts)
and the saved startup commands, keybindings and QML imports. It includes Qt 5
compatibility effects for Quickshell, Qt5 Kvantum styling, Lua syntax-checking
tools, Zsh completions, MPV with MPRIS and online playback support, OpenSSH,
the dock, Thunar volume/archive/thumbnail support, MTP, PipeWire ALSA support
and SOF firmware. GLib development tools are included for the SwayNC build.
Qt6 declarative/SVG/Wayland modules and FFmpeg are pulled in by package dependencies.

Upstream's `waybar-git` is intentionally replaced by the official `waybar`
package used by this snapshot. AGS (the legacy `SUPER CTRL A` binding),
ASUS-specific buttons (`asusctl`/`rog-control-center`), NVIDIA drivers, SDDM,
UWSM login, a web browser, and optional tools such as Btop and Nvtop
still require separate installation when wanted. The configured
overview uses Quickshell. NetworkManager/Bluetooth service activation and login
manager setup remain the host system's responsibility; package installation
alone does not configure those services.

## WhiteSur Big Sur icons

The GTK settings select `WhiteSur-dark`. Full installation fetches the
upstream [WhiteSur icon
theme](https://github.com/vinceliuice/WhiteSur-icon-theme) and installs it into
the target user's icon directory. No separate theme command is needed. Restart
file manager and GTK apps after installation.

## Backup / update this repository

From your working desktop:

```sh
cargo run -- --update
git diff --stat
git diff
git add .
git commit -m "Update active desktop configuration"
git push
```

`--update` snapshots the selected files again, follows runtime helper references,
prunes unused Waybar module definitions, and removes only files managed by the
previous snapshot that are no longer selected. It never copies the whole home or
deletes existing unrelated repository files. It does not upgrade system packages,
commit, or push for you.
Review the diff before publishing, especially if you add custom commands or URLs.

Absolute paths under the source home become `@@DOTFILES_HOME@@` in tracked text;
installation replaces this token with the target home. Selected symlinks become
relative links into the snapshot. The stock first-boot theme-reset command is
commented out in the snapshot so it cannot undo the saved appearance; Fcitx is
started alongside the desktop. Those are deliberate portability adjustments.

Wallpapers are stored in `assets/wallpapers/` in this repository. The Rust
installer copies them to `~/Pictures/wallpapers/` (preserving subdirectories),
and rewrites the selected wallpaper symlinks to point there. Repository assets
stay in place; existing destination files receive the same backup and rollback
handling as configuration files. `--update` captures selected wallpapers back
into `assets/wallpapers/`, without copying the whole wallpaper collection.

Hyprlock assets use the same mapping approach: `assets/hyprlock/` is installed
to `~/.config/hypr/lock-assets/`, and `--update` captures them back into
`assets/hyprlock/`. Existing runtime assets receive normal backups and rollback.

After directly editing a snapshot file in this repo, update its integrity record:

```sh
cargo run -- --seal
```

## Backups and validation

Every apply run saves replaced files/symlinks under
`~/.local/state/dotfiles/backups/<timestamp>/`, with a `restore.json` journal.
An installation failure restores files already changed by that run. Unrelated
configuration files are left alone. Package transactions are not rolled back.
Existing symlinks in parent directories are rejected before file installation.

Test configuration deployment without touching your live desktop:

```sh
cargo test --locked
cargo run -- --install --dry-run
cargo run -- --install --config-only --apply --target-home /tmp/dotfiles-preview --portable-monitor
```

Desktop appearance and input-method behavior still require a real Hyprland
session to verify. The Burmese tray-label color issue was not confirmed fixed
when this snapshot was made.

## Attribution

Desktop configuration and helpers derive from
[LinuxBeginnings / Hyprland-Dots](https://github.com/LinuxBeginnings/Hyprland-Dots)
and [Arch-Hyprland](https://github.com/LinuxBeginnings/Arch-Hyprland).
Retained files keep their copyright/license headers. See `LICENSE`.
User-selected wallpaper assets retain their original authors' rights.

## SwayNC playback timeline

The media card includes a blue playback progress bar and elapsed/total time.
This uses a small patch to SwayNC 0.12.7 because the stock widget has no timeline.
The source patch and build helper are included in `.config/swaync/`.
The installer package list includes `base-devel`, `meson`, `ninja`, `vala`,
`blueprint-compiler`, and `sassc` for this build. Pacman resolves their dependencies.
After restoring the dotfiles on another machine, install the build dependencies
and run:

```sh
sudo pacman -S --needed base-devel git meson ninja vala blueprint-compiler sassc
~/.config/swaync/build-media-progress.sh
```

The helper builds pinned upstream source, installs `~/.local/bin/swaync-media`,
and creates a user service override. The distribution package remains installed.
Rebuild after incompatible library upgrades. The bar updates once a second while
the panel is visible; unknown durations display `--:--`. It is a progress indicator,
not a seek control.

To return to the distribution binary, remove only
`~/.config/systemd/user/swaync.service.d/media-progress.conf`, then run
`systemctl --user daemon-reload && systemctl --user restart swaync.service`.

### Audio visualizer

The Waybar audio item shows eight thin Braille dot Cava spectrum bars at 30 FPS, without a spinner
or playback icon. Playerctl supplies playback state and artist/title tooltips,
preferring a playing player. Non-MPRIS audio still drives the visualizer. Each
module owns and cleans up its Cava process and temporary config.

### VPN Control

The native Rust VPN popup is part of `dotfiles-desktop`, the existing desktop
helper. The normal configuration installer deploys the Waybar module and binary;
there is no separate workspace or application installation. GTK4,
`gtk4-layer-shell`, and `iso-codes` are included in the desktop dependency list.
On a machine without those development libraries, install them before building
this helper (`sudo pacman -S --needed gtk4 gtk4-layer-shell iso-codes`).

Install and activate ExpressVPN separately using the vendor's instructions.
The integration was verified against `expressvpnctl 5.0.1+11498`. Its daemon must
be available. Applying the configuration automatically runs
`expressvpnctl background enable` when the CLI is installed, so its daemon can
start without the official GUI. If ExpressVPN is not installed or authenticated,
the installer leaves it alone and prints a warning when background mode cannot
be enabled. The helper never reads credentials or needs root during normal use.

- Click the VPN shield to open the popup and select the Outline or ExpressVPN tab.
- Use the selected provider’s connection button. Commands are serialized; transitions
  disable further connection actions until the CLI reports a stable state.
- While connecting or reconnecting, use **Cancel** in the popup to stop the
  attempt and disconnect.
- Use Change Location to search live CLI regions, select a server, or favorite
  it. Smart Location appears when returned by the CLI. Recent locations record
  accepted connect requests, including requests whose eventual connection fails.
- Escape, the close button, or a click outside the card closes it. Tab/Shift-Tab,
  Enter and Space navigate standard GTK controls. Opening VPN closes the calendar.
- The popup follows the pointer's monitor and top Waybar geometry, horizontally
  near the clicked module. Its transparent overlay reserves no desktop space.
- Favorites and recent selections are saved atomically in
  `${XDG_CONFIG_HOME:-~/.config}/dotfiles/expressvpn.json`; this private file is
  not included in the desktop snapshot.

The per-session GApplication service starts automatically with Waybar; no
separate systemd user unit is needed. It monitors `connectionstate`, `region`, and
`protocol` using the CLI's monitor command. It remains running when the card is
closed so Waybar stays synchronized; monitor failures retry after five seconds.
The module consumes atomic status updates from `$XDG_RUNTIME_DIR/dotfiles-vpn`.
Multiple bars and rapid popup clicks share one D-Bus application instance.
No periodic public IP polling is used. `curl https://ifconfig.co/json` runs with
HTTPS-only transport, connection/overall timeouts and a response size limit.
One per-session lookup runs at startup and after a completed VPN connection,
disconnect, cancellation, or Wi-Fi connection change. Nearby events share one
lookup after routes settle. Both tabs display the same cached network details.
A transition hides the previous verification, and a failed lookup displays
Unavailable until the next network event. Country flags
use the system ISO country metadata; an unknown country uses a neutral flag.

Duration is explicitly labeled **Observed session**: the verified CLI exposes no
connection start timestamp. Restarting the service or reconnecting resets the
observation clock. The dashboard displays the actual `Protocol in use` from
`expressvpnctl status`; Settings also shows the configured protocol preference,
which may be `auto`. Settings is informational; account, Network Lock, and
protocol changes remain under ExpressVPN's own controls.

For manual launching or troubleshooting:

```sh
~/.local/bin/dotfiles-desktop --vpn popup
~/.local/bin/dotfiles-desktop --vpn toggle
~/.local/bin/dotfiles-desktop --vpn close
~/.local/bin/dotfiles-desktop --vpn waybar
```

A graphical Wayland session with a session D-Bus and the layer-shell protocol is
required. An exclusive keyboard grab implements outside-click dismissal; while
open, the transparent overlay intercepts clicks on that monitor. No activation
key is requested. CLI errors remain visible in the popup and Waybar tooltip.

Run `cargo run -- --check` to verify snapshot integrity and syntax for bundled
shell, Lua, JSON/JSONC, and TOML files. The installer runs this validation before
deploying configurations. Validate Rust changes with `cargo fmt --check`,
`cargo clippy --all-targets -- -D warnings`, `cargo test`, and
`cargo build --release`. Backend tests cover the installed CLI's plain-text
states/regions, argument boundaries, subprocess failures/timeouts, and typed IP
JSON. Live connect/disconnect/server switching and monitor placement require an
authenticated daemon and an active Hyprland session.


### Outline VPN

The Outline tab offers Connect, Cancel, or Disconnect. Outline uses `dotfiles-desktop --outline` and a root-owned Rust helper installed by `cargo run -- --install --apply`. The installer initializes `~/.env.vpn` on first install. See the [Outline setup and recovery guide](outline.md).
