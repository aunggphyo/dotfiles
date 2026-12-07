# Waybar calendar

A 460×280 logical-pixel, on-demand Quickshell popup. It uses the existing
JetBrainsMono Nerd Font Mono, a 160px-wide selected-date card, a fixed
Monday-first six-week grid, and the requested charcoal/blue palette. Selection
has a filled blue rounded square with a 4px radius; today has a blue outline when another date is selected.
The footer shows the full selected date. There are no calendar events or external
accounts, and no service runs while the popup is closed.

## Install on this desktop

The calendar is included in `cargo run -- --install`. Choose the full desktop
or configuration-only installation in the menu; both install the popup, Rust
helper, clock binding, palette and layer rule. Full installation also installs
the desktop dependencies. No separate calendar installation is required.

Dependencies: Hyprland, Waybar, **Quickshell 0.3.2 or later**, GNU coreutils (`timeout`), and
JetBrainsMono Nerd Font. Qt Quick, Qt Quick Controls and Qt Wayland come with the
Quickshell dependency chain. Rust/Cargo is needed to build and install the helper. Python and Node are not
needed by the calendar or its tests.

On Arch, install missing dependencies using your existing package manager:

```sh
sudo pacman -Syu --needed waybar rust ttf-jetbrains-mono-nerd
yay -S --needed quickshell
```

Keep Quickshell built against the installed Qt version. This machine's existing
package warned that it was built against Qt 6.12.0 while Qt 6.12.1 is installed.
The preview worked, but rebuilding Quickshell through your AUR helper resolves
that warning.

To update only the calendar on an existing desktop, run from the repository root:

```sh
cargo run --release -- --install-calendar
hyprctl reload
pkill -SIGUSR2 -x waybar
```

The targeted installer updates only the clock binding, appends a bounded CSS
palette block, adds the calendar-specific Lua layer rule, and copies the popup
and launcher. It preserves other modules and clock formats. It expects this
repository's existing JSON `Modules` file and Lua layer-rule helper; it validates
them before writing. Every overwritten file is backed up under
`~/.config/calendar-backups/<timestamp>/` (or `$XDG_CONFIG_HOME`). The Rust
executable is installed to `~/.local/bin/dotfiles-desktop` and is also backed up
when overwritten. It does not
install packages, restart the desktop, or start a persistent process.

The complete desktop installer also includes these files through `snapshot.json`.
Future `--update` captures the calendar directory.

## Controls

- Left-click the clock to open; click again, click outside, or press Escape to close.
- Right-click the clock to switch its existing alternate format.
- Use the arrows to browse months and click a date to select it.
- Today selects the current system date and returns to its month.
- Tab focuses the buttons; Enter/Space activates them.

Selection is local to each opening. The current-day indicator updates while open.
Dates use local time, including leap years and year boundaries. Six rows remain
visible in every month. Selecting an adjacent-month date switches to that month.

## Placement and animation

The launcher reads `hyprctl -j monitors`, `cursorpos`, and `layers` when opening.
It chooses the monitor containing the clicked clock, calculates Waybar's actual
bottom edge in logical coordinates, and adds 8px. Fractional scale, rotated
outputs, negative origins and different bar heights are supported. Quickshell
handles device-pixel scaling. The popup is horizontally centered on that output.
Your existing center group contains a separator and notifications beside the
clock; those modules remain in place, so the clock itself is slightly right of
the screen midpoint. Waybar does not expose module rectangles through `hyprctl`.

The overlay layer ignores exclusion zones and reserves no desktop space.
The dedicated Lua `no_anim` rule prevents compositor animation from adding to
the popup's own 120ms fade and 6px downward slide. A
[Hyprland focus grab](https://quickshell.org/docs/v0.3.2/types/Quickshell.Hyprland/HyprlandFocusGrab/)
dismisses the popup on outside clicks, including on another monitor.
A file lock covers startup and the process lifetime, and Quickshell's duplicate
guard provides a second check. A brief 250ms close debounce absorbs the clock
click release before the process exits.

The palette block sets the Waybar surface to `#0D0F18` and module surfaces to
`#292D39`. Existing module-specific status colors and all other CSS remain in the
stylesheet. To retain your prior Waybar surfaces, remove only the marked palette
block; the popup styling is independent.

## Files and customization

- `.config/quickshell/waybar-calendar/shell.qml`: complete UI, palette and animation.
- `src/calendar.rs`: Rust grid arithmetic, geometry, process lock, toggle and installer.
- `src/calendar_palette.css` and `src/calendar_rule.lua`: installer templates.
- `.config/hypr/waybar/Modules`: clock action and right-click alternate format.
- `.config/hypr/waybar/style.css`: Waybar palette block.
- `.config/hypr/UserConfigs/user_layer_rules.lua`: calendar-specific layer rule.

To preview directly from the checkout, run:

```sh
cargo run -- --calendar
```

Use the same launcher path to toggle a preview. The Waybar binding targets the
installed copy. Do not run repository and installed previews simultaneously.
The targeted installer supports `--config-dir PATH` and sets the clock command
to use that configuration directory.

## Verify and restore

```sh
cargo test --locked calendar::tests
```

Tests cover six-row Monday-first grids, leap centuries, month/year
rollover, monitor geometry, installation idempotence, backups and preservation of
unrelated modules. The Rust migration needs an interactive desktop check for popup placement and
multiple monitors. QML retains UI bindings and local-date formatting; Gregorian
grid calculations run in Rust and do not depend on timezone or DST.

To restore, copy the backed-up `hypr/waybar/Modules`, `hypr/waybar/style.css` and
`hypr/UserConfigs/user_layer_rules.lua` from the chosen backup into the matching
paths beneath `~/.config`, then reload Hyprland and Waybar as above. Any restored
popup files are also present in subsequent installation backups. Newly installed
calendar files can remain unused after restoring the clock binding.
