# Arch

A Rust CLI and desktop configuration for Hyprland on Arch Linux.

## Install

Run as your normal user.

**From GitHub** ([install.sh](https://raw.githubusercontent.com/aunggphyo/dotfiles/main/install.sh))

```sh
curl -fsSL https://raw.githubusercontent.com/aunggphyo/dotfiles/main/install.sh | bash
```

The installer shallow-clones into `~/Projects/dotfiles` and allows Cargo
downloads on the first build. Reruns reuse the checkout and build offline by default.

**From a local checkout**

```sh
git clone https://github.com/aunggphyo/dotfiles.git
cd dotfiles
./install.sh --online
```

Use `./install.sh` for an offline build with cached dependencies. Both methods
install missing build prerequisites and set up Rust 1.89+ if needed.

Use `--no-sddm` to skip the SDDM theme and `--no-path` to leave PATH alone.
For remote options, use `bash -s -- --online --no-sddm` at the end of the pipeline.

## Deploy the desktop

Open a new terminal and run:

```sh
arch install --apply
```

This installs desktop packages, enables NetworkManager and Bluetooth, and backs
up and deploys the configuration. Use `arch install --dry-run` to preview or
`arch install --config --apply` to deploy without changing packages.
If you skipped PATH setup, use `~/.local/bin/arch`.

## Clean Manager

`arch clean` opens a tabbed manager for history, package caches, build output,
project dependencies, and system caches. Select targets, then review and confirm
cleanup. The CLI can preview the same scopes without deleting anything.

```sh
arch clean --dry-run
arch clean --package-caches --node-modules --dry-run
arch clean --shell --shell-mode duplicates --yes --confirm-shell
```

Projects are discovered under `~/Projects` by default. Use repeatable `--root`
arguments to preview other project directories, or configure multiple roots
for the popup and CLI. See [Clean Manager](docs/cleanup.md) for configuration,
installation, and supported cache locations.

## Documentation

- [Desktop tools](docs/desktop-tools.md)
- [Shared radius system](docs/radius_system.md)
- [Lucide icons](docs/lucide-icons.md)
- [Native lock screen](docs/lockscreen.md)
- [Waybar tooltips](docs/waybar-tooltips.md)
- [Google Calendar user guide, troubleshooting and setup](docs/calendar.md)
- [License and credits](docs/license-and-credits.md)
