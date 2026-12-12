# Arch mpv

`arch-osc.lua` is a native Lua/ASS controller. It keeps video at full window size,
uses the compositor's existing borders, shadows, and rounding, and preserves
mpv's decoding, shaders, audio output, and shortcut actions. Audio playback gets
a window through `force-window=yes`. No third-party OSC, processes, or icon fonts
are required by the controller; icons are native vectors.

Icons use the exact pinned [Lucide SVG sources](https://github.com/lucide-icons/lucide/tree/a0a9aa6f81ba6d9edce3d93eef9ca1326d24b3a0/icons)
in repository `assets/icons/lucide/` (installed to `~/.config/arch/icons/lucide/`). `arch-icons.lua` centralizes precomputed ASS contours, preserving
24×24 viewBoxes, 2-unit strokes, round caps/joins, and transparent interiors. Volume
uses volume / volume-1 / volume-2 / volume-x; playback uses rewind / play / pause /
fast-forward; secondary controls use captions / list-video / settings / maximize /
minimize. Overflow and menu selection use Lucide ellipsis and check vectors, too.
Primary play/pause icons are 24px, rewind/forward 18px, volume 20px, and secondary
controls 16px. All mouse targets and layout anchors remain independent of the icons.

The pinned upstream ISC and applicable Feather MIT notices are in
`assets/icons/lucide/LICENSE` and embedded in the registry. To regenerate, run
`cargo run --features icon-generation -- icons generate` from the repository. The build-only converter is Rust; no external conversion programs run.
mpv never runs a converter. `arch install --apply` deploys the checked-in files. ASS's cubic curves approximate SVG circular
arcs at subpixel precision; icon data is cached by size and layout position.

The panel uses independent absolute anchors for volume, playback, and secondary
controls. The compact panel is 70px tall, with 12px horizontal and 8px vertical
padding, a 30px control row, and a 6px row gap. At widths below 320 logical pixels, secondary controls move into the
ellipsis menu. Very small viewports scale the entire logical UI down to retain
separate targets and the center play overlay. The 520px reference width grows
fluidly with the player viewport, including any letterboxing:

```text
dpi = display-hidpi-scale (or 1 when unavailable)
ratio = min(osd-width / (1920 * dpi), osd-height / (1080 * dpi))
fluid = clamp(ratio ^ 0.75, 0.85, 1.6)
scale = configured scale * dpi * fluid
```

DPI is removed before measuring the viewport against the reference and applied
once afterward. Neither monitor resolution nor video dimensions drive layout.
The shorter relative axis prevents ultrawide or narrow windows from oversizing
the controls. At 1× DPI, the default width is about 442px at 720p, 520px at 1080p,
645px at 1440p, and 832px at 4K. The 0.85 floor retains legibility at 720p; existing
16/18/20px icon proportions and the 6px segmented timeline remain intact.

All drawing uses one logical ASS canvas; mouse areas and pointer coordinates use
its same scale. This scales padding, radii, icons, fonts, timeline segments,
tooltips, menus, and bottom inset together. The panel also fits within 78% of the
viewport, with at least 8 scaled pixels on either side. When needed, a final fit
constraint overrides the scale floor to keep targets separate in tiny windows.
Timestamp slots reserve eight monospace characters (and expand for longer known
durations), so elapsed time and volume changes cannot move the timeline or the
independently centered playback group.

Viewport/DPI observers invalidate a cached layout; only changed width, height,
DPI, or timestamp capacity rebuild it. Video margins and playback frames do not
recalculate geometry. Resizing and display-scale changes update the canvas and
mouse areas together on the next scheduled render without restarting mpv.

Wheel over the volume group adjusts the actual mpv volume by five percentage
points. Clicking toggles the separate mute property without changing volume.
The neutral speaker with a dash means zero volume; the crossed speaker means
explicit mute. Timeline clicks and drags seek continuously, including in gaps.
Unknown-duration or non-seekable inputs display progress when available but do
not accept seeks. There is no volume slider.

Subtitle and audio lists use mpv track IDs; choosing a subtitle also enables
subtitle visibility. Playlists and all long menus scroll with the wheel. Settings
offer speed presets, audio/subtitle selection, file looping, and aspect ratios.
Only an open popup captures Escape and outside clicks. Dragging captures the
pointer across the window until release; ordinary mouse handling remains
available outside the panel and paused center button.

## Playback feedback

Keyboard shortcuts and the wheel outside the controller show a top-center card
for 1.5 seconds. The same Lua script draws it with the controller's Lucide ASS
vectors, theme and viewport scale. Volume uses the configured `volume-max` and
only the portion above 100% uses the amber fill. The percentage and the mute
icon reflect MPV's own volume and mute properties. Wheel or click actions over
the bottom controller, including timeline drags, leave feedback to that
controller.

`input.conf` preserves the default keys and action amounts for volume, seeking,
speed, equalizer controls, track and chapter switching, delay, and pause. It
suppresses native text and bars for these handled actions. `o` and `P` show
playback position in the compact card. Unhandled commands, errors, diagnostic
overlays, and MPV's explicit `O` display-level toggle retain native feedback.
Hue is observed, so a custom shortcut can use `no-osd add hue 1` without
replacing an existing key. Direct volume and property changes via IPC are
observed after media starts. Scripted seeks can opt in with
`script-message-to arch_osc feedback seek 5`. Ordinary playback time changes
and initial property values do not show the card.

## Theme and configuration

Run `arch desktop popup-theme --sync` after theme changes. The existing Rust theme
generator writes `script-opts/arch-theme.json` atomically, taking surface, font,
foreground, borders, hover colors, and radii from Arch's shared popup tokens. It
reads semantic volume colors directly from `arch/notifications/style.css`; the
played timeline uses that shared green. Theme generation never writes mpv.conf,
the controller, or arch-osc.conf. A running player reloads tokens on file load,
control reveal, or pointer entry into the panel. For immediate reload, send
`script-message-to arch_osc reload-theme` through mpv IPC or the console.

Adjust layout and timing in `script-opts/arch-osc.conf`. Dimensions are logical
pixels; delays are seconds; opacity is 0–1; panel width is a percentage. The
reference defaults are 78% / 520px, 92% opacity, 12px radius, 16px bottom inset,
2s auto-hide, 800ms tooltips, 40 segments, 6px height, 2px gaps, 5% volume steps,
10s seeks, and a 150ms fade. The default panel radius follows the generated LG
radius; explicit non-default values override it. Seek tooltip labels reflect the
configured step. Set `osc=yes` and disable this script and its accompanying `input.conf` to
restore stock mpv controls and input feedback.

ASS provides translucency rather than backdrop blur. The compositor owns window
rounding and shadows; none of its rules are changed. The cursor uses mpv's native
fullscreen auto-hide and input-section suppression while controls are hovered.
No constant redraw timer runs when controls are hidden or playback is paused.

## Verification

From the repository root:

```sh
luac -p .config/mpv/scripts/arch-osc.lua
cargo test --test desktop mpv::osc -- --ignored
cargo fmt --check
cargo test --locked
arch check
# Optional: opens a temporary player window and tests actual mpv input/rendering.
cargo test --test desktop mpv::live -- --ignored
# Compare every SVG reference with actual libass rendering at all icon sizes.
cargo test --test desktop mpv::icons -- --ignored
```

The Rust test uses a Lua fixture to drive the real script against an mpv API stub with a controlled
clock. It covers independent alignment, volume bounds and mute preservation,
delayed/cancelled tooltips, continuous drag seeking and gap clicks, partial and
complete segments, non-seekable input, settings, track menus, playlist scrolling,
auto-hide, long timestamps, resizing/scaling, and cleanup. Rust tests verify
palette export, generation idempotency, and preservation of custom mpv options.

Live mpv 0.42.0 was also exercised with generated 20-second and 2-hour video,
audio-only input, two subtitle and audio tracks, an 80-entry playlist, and an
unseekable MPEG-TS pipe. IPC-driven clicks, wheel input, drag seeking, track
selection, windowed/fullscreen playback, and screenshots verified actual ASS
rendering. The live desktop uses 1.2× display scaling; other scale factors and
small/large geometries are covered by the controlled Lua harness. Compact-panel
checks also resize the actual temporary Hyprland player to 320×400, 640×360, 1000×600, and 1440×900,
exercise the overflow menu, and verify auto-hide and pointer reveal. Native cursor
hiding depends on the VO/compositor and was configured rather than visually
asserted. Network live-stream behavior beyond the unseekable pipe was not tested.

Responsive scaling verification also covers 100×60 through 3840×2160 viewports,
ultrawide and portrait windows, DPI factors 1/1.25/1.5/2, fixed timestamp slots,
volume 0/99/100 alignment, exact segment-gap progress, and viewport property
precedence over media dimensions. Live tests use the available Hyprland display
at 1.2× scale, resize the temporary player, and exercise fullscreen transitions.
Physical multi-monitor moves and 4K output require hardware not available in this
session; their viewport/DPI transitions are simulated in the Lua harness.
