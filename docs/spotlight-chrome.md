# Spotlight chrome consistency

The Application Launcher is the reference. Its existing header, search field,
shortcut groups and primary action are extracted into shared QML components under
`.config/quickshell/shared/Spotlight*.qml`. Launcher-derived values are recorded in
`spotlight_metrics.json` and included in the existing Rust popup theme output.
Rofi consumes generated tokens from those same values through
`hypr/rofi/spotlight-chrome.rasi`.

Measured reference geometry, in logical pixels:

- Header inset 16; icon slot width 14; Lucide image size 22; icon/input gap 12.
- Search field x=42, y=18, height=26, baseline=37.375 on the current system font.
- Header content height 30, with the existing 16-pixel top/bottom padding.
- Footer content height 26, inset 16, and existing 12-pixel top/bottom padding.
- Arrow/Enter keycaps 18×20; Esc 32×20, with the launcher's original fills,
  borders, text, radii and spacing. The primary action uses its original separate
  Enter keycap and transparent resting background.

QML coordinates for the launcher before and after extraction match exactly.
Launcher, Workspace Layout, Web Search and the SSH host search share the same
input coordinates and baseline. SSH keeps its existing 16-pixel search font;
font metrics align its baseline without resizing the text. Its locked, form and
settings views retain their existing actions, shortcuts and content.

Wallpaper Picker keeps its 880-pixel width, four-column grid, thumbnail dimensions
and result styling. Its footer says `Apply`, with only the Enter keycap filled.
The Rofi adapter accounts for the outer window border when positioning header and
footer children. Its search SVG is the existing Lucide source, tinted with the
existing muted theme color during theme synchronization.

Validation:

- Full Rust suite: 128 passed.
- `tests/qml/spotlight_chrome.py`: geometry/keycap assertions and rendered captures
  for Launcher, Workspace Layout, Search, and SSH list/locked/form/settings views.
- `tests/qml/spotlight_lifecycle.py`: repeated opening/closing and stale-callback
  checks; `tests/qml/workspace_layout.py`: existing dynamic sizing and keyboard tests.
- New shared QML components pass Qt 6 qmllint without diagnostics. Full-shell lint
  still reports installed Quickshell type-metadata/import diagnostics; actual
  Quickshell runtime loading and rendering pass.
- `arch check`: 57 configuration/script files validated.
- Rendered Launcher, Workspace Layout, Search, SSH and the real Rofi wallpaper
  grid were visually inspected. The capture harness executes no menu actions.

The active configuration and installed release binary match the repository.
