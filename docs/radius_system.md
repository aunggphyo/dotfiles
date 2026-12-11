# Arch radius system

The radius constants in `src/desktop/popup_theme.rs` are the source of truth. The existing `arch desktop popup-theme --sync` command generates each framework's supported format; no dependencies or build scripts were added.

| Token          | Pixels | Main uses                                                         |
| -------------- | -----: | ----------------------------------------------------------------- |
| radius-xs      |      4 | Small badges, keycaps, notification app icons                     |
| radius-compact |      5 | Battery power mode buttons                                        |
| radius-sm      |      6 | Waybar items, icon buttons, tooltips                              |
| radius-md      |      8 | Groups, search/form fields, rows, segmented containers            |
| radius-lg      |     12 | Standard tiled/floating windows, menus, notification center/cards |
| radius-xl      |     16 | Large desktop overview surface                                    |
| radius-full    |   9999 | Progress indicators, sliders, switches, radio controls            |

## Framework mappings

- Hyprland consumes generated `hypr/radius.lua`; existing application rules and rounding power are preserved. Fullscreen uses the compositor's existing square-edge behavior.
- Waybar consumes generated `hypr/waybar/radius.css`. GTK 3 does not support numeric CSS variables, so the generator emits radius-only selectors. No backgrounds, padding or dimensions are added.
- Rust notification UI and GTK 3 menus consume generated `hypr/waybar/popup.css`. Duplicate radii were removed from notification and menu styles. Existing GTK overflow clipping on notification surfaces, icons and artwork is retained.
- Rofi consumes generated `hypr/rofi/popup-tokens.rasi`. Wallpaper frames use 8px and their inset images 6px.
- Quickshell consumes generated `quickshell/shared/popup_defaults.json`. Existing semantic names (`panelRadius`, `rowRadius`, `controlRadius`, `compactRadius`, `badgeRadius`) map to the same shared constants.
- Rounded popup cards and overview thumbnails use Quickshell's existing `ClippingRectangle`, with `contentInsideBorder: false` to preserve allocations and full-width separators. Shadows follow their target's radius.
- SDDM consumes generated `components/Radius.qml`, shipped with the independently installed greeter. Its installed system theme was updated without restarting the display manager.
- Existing search fields with no background remain transparent; no new control surfaces were introduced.

## Deployment and conflicts resolved

Repository and active local configuration were updated. The rebuilt release binary was installed atomically to `~/.local/bin/arch`. Hyprland reloaded without configuration errors, Waybar received its supported SIGUSR2 reload, and the native Rust notification daemon reloaded CSS without losing history. Existing Quickshell instances automatically reloaded their changed files. Rofi and wlogout load the new tokens when opened.

The active popup CSS and Rofi tokens still used 6px main surfaces despite the repository's 12px tokens; the old installed CLI could also reproduce the old values. The active power-menu buttons used 6px instead of the repository's 8px. These conflicts are resolved through the rebuilt generator and a full token sync.

Backups of the previous active files, binary and installed greeter components are under `/tmp/nox-radius-baseline-7pn2ov01` for this session.

## Validation

- `cargo fmt --all --check`: passed.
- `cargo test --offline`: 66 unit tests and 43 integration tests passed.
- `cargo clippy --offline --all-targets`: completed with two existing warnings in `src/workflows/hardware.rs` (`unnecessary_to_owned` and `collapsible_if`). Strict `-D warnings` is blocked by those existing warnings; unrelated functionality was left unchanged.
- `arch check`: 52 configuration/script files validated, including Lua syntax and snapshot checksums.
- GTK 3 parsed Waybar, GTK menu and power-menu styles without errors; GTK 4 parsed native notification CSS without errors.
- All 33 Rofi themes parsed successfully.
- Qt greeter tests: 9 passed.
- Seven Quickshell configurations loaded successfully. Live checks opened launcher, SSH Manager, calendar, web search, battery menu, clipboard/wallpaper fixture menus and both overview surfaces. Notification center and an isolated test notification card were inspected; the test notification was then removed.
- Waybar backgrounds were rendered against reference corner geometry for normal, hover, active, selected and disabled states: bar 12px, groups 8px, workspace/taskbar/tray items 6px.
- A disposable application verified tiled, floating and fullscreen states; screenshots confirmed square fullscreen edges. It was closed and the previous focus restored.
- A scope audit against the starting files verified unchanged non-radius CSS/JSON properties and unchanged QML typography/layout. Separators retain their original width and square geometry.

## Limits and existing issues

- GTK 3 has no supported numeric CSS custom properties; generated literal selectors are its shared-token mapping.
- Hyprlock's existing avatar circles, vector power glyphs and baked password-frame artwork remain unchanged. The password frame has an embedded capsule shape; it cannot consume a live numeric radius without changing its assets. Third-party GTK/Qt/Kvantum application themes likewise retain their own asset geometry; compositor clipping remains 12px for ordinary windows.
- No separate OSD implementation exists beyond native notification cards/progress, so no new OSD was created.
- Existing Quickshell startup warnings about asynchronous theme values, the Qt/Quickshell package version mismatch, and an existing Hyprview initial-layout `zIndex` warning are outside this radius change. Live surfaces rendered after initialization.
- The native Rust notification service reloads through `arch notify-client -R -rs`.
- The login manager was not restarted during the session. Greeter behavior was validated using the project's Qt test harness; installed files will be used at the next greeter launch.

## Modified files for this task

- `.config/gtk-3.0/gtk.css`
- `.config/hypr/radius.lua`
- `.config/hypr/rofi/config-ghostty-theme.rasi`
- `.config/hypr/rofi/config-kitty-theme.rasi`
- `.config/hypr/rofi/config-wallpaper.rasi`
- `.config/hypr/rofi/config-zsh-theme.rasi`
- `.config/hypr/rofi/popup-tokens.rasi`
- `.config/hypr/rofi/spotlight.rasi`
- `.config/hypr/rofi/style.rasi`
- `.config/hypr/user_configs/user_decorations.lua`
- `.config/hypr/waybar/popup.css`
- `.config/hypr/waybar/radius.css`
- `.config/hypr/waybar/style.css`
- `.config/quickshell/app_launcher/shell.qml`
- `.config/quickshell/battery_menu/shell.qml`
- `.config/quickshell/overview/common/Appearance.qml`
- `.config/quickshell/overview/common/widgets/StyledRectangularShadow.qml`
- `.config/quickshell/overview/common/widgets/StyledToolTipContent.qml`
- `.config/quickshell/overview/modules/overview/OverviewWidget.qml`
- `.config/quickshell/overview/modules/overview/OverviewWindow.qml`
- `.config/quickshell/qs_hyprview/modules/SearchBox.qml`
- `.config/quickshell/shared/popup_defaults.json`
- `.config/quickshell/ssh_manager/shell.qml`
- `.config/quickshell/waybar_calendar/shell.qml`
- `.config/quickshell/web_search/shell.qml`
- `.config/sddm/theme/components/CompactKeyboard.qml`
- `.config/sddm/theme/components/GlassSurface.qml`
- `.config/sddm/theme/components/IconButton.qml`
- `.config/sddm/theme/components/Radius.qml`
- `.config/sddm/theme/components/Selector.qml`
- `.config/sddm/theme/components/qmldir`
- `.config/arch/notifications/style.css`
- `.config/wlogout/popup.css`
- `snapshot.json`
- `src/desktop/popup_theme.rs`
- `src/snapshot/mod.rs`
- `tests/native_desktop.rs`
- `docs/radius_system.md` (this report)
