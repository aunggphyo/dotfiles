# Desktop popup performance — 2026-12-12

The changes are installed in `~/.config/quickshell` and `~/.local/bin/arch`; the
notification service was restarted. Repository checksums are updated. No runtime
packages, services, visual styles, dimensions, keyboard shortcuts, or animation
durations were added or changed.

## Findings and scope

The reported long Output Device Selector stall **was not reproduced** in the
baseline automated test. Quick Settings is Rust/GTK, not QML. Its menus already
used persistent MenuButton/Popover widgets, cached devices, worker-thread queries,
and a persistent `pactl subscribe` connection. Opening the dropdown itself already
launched zero audio commands. Both baseline and final selector samples met 50 ms;
these results do not establish that the user's intermittent stall is eliminated.

Confirmed unnecessary work and lifecycle problems:

- Opening Quick Settings requested two default-device queries and two complete
  device enumerations despite the persistent audio subscription. Reopening now
  uses the cached snapshot. Device changes still refresh asynchronously.
- Default-device changes rebuilt every audio row and its activation connection.
  Rows are now reconciled by device name; selection changes update labels,
  selection, and checkmarks. Unaffected rows survive virtual-device hotplug.
- Tooltip lease acquisition and release made synchronous session D-Bus calls in
  GTK input/hide callbacks (up to the existing two-second timeout per call).
  Quick Settings now uses asynchronous calls and cancels stale presentation
  requests. Tooltip suppression still completes before presentation.
- An obsolete, replaced notification daemon was still alive alongside the active
  systemd daemon. It retained subscriptions and about 133 MiB RSS. It was stopped;
  future daemons quit when they lose either owned bus name. Replacement was tested
  on an isolated session bus.
- Exiting daemons/tests left orphaned `pactl subscribe` children behind. The audio
  watcher now weakly references its owner; application shutdown and owner drop
  stop the child. The existing rustix dependency sets a Linux parent-death signal
  in the child setup hook, covering abnormal process exits as well. Verified
  orphan subscriptions from the obsolete daemon and test runs were removed.
- Battery, Calendar, Workspace Layout and Web Search discarded their QML engines
  between sessions. They now retain initialized components/data for 60 seconds
  after closing, then exit. No new daemon was introduced.
- Battery/Calendar also restarted their tooltip helper for every opening. The
  existing helper now optionally accepts revision-tagged acquire/release messages
  over its existing stdin/stdout and retains its session-bus connection. Old
  one-session helper callers retain their original protocol.
- Calendar spawned `arch calendar grid` and parsed JSON for every month change.
  It now uses the repository's existing `calendar.js` for the same 42-date grid.
- Battery's periodic refresh and profile watcher and Calendar's date timer now
  stop while hidden. Delayed grab/refresh/close callbacks are canceled or checked
  against current state. Reopening cancels departure/unload callbacks while
  preserving the existing animations.
- SSH Manager kept a transparent Wayland window mapped when closed. It now
  unmaps the window while retaining its QML component. Its backend still closes
  and secrets are still cleared on close; unlocked credentials are not cached.
- Launcher focus callbacks now check that the popup is still open. Its existing
  application model remains cached and its existing asynchronous refresh remains.
- Quick Settings retains the compositor-maintained language snapshot between
  openings. Hardware slider reads, selection writes and audio snapshots remain
  off the GTK thread. Rapid device selections are serialized with a latest-pending
  selection rather than overlapping stream-migration commands.

The Notification Center already retains its windows/history; no row/layout
redesign was warranted. Clipboard and Wallpaper use Rofi, Power uses wlogout;
these remain on demand rather than permanently caching three more processes.
Wallpaper video/GIF thumbnail generation can still delay a cold picker when its
thumbnail cache is missing. The existing thumbnail cache is retained. These
unchanged external menus were source-audited and exercised by the existing fake-tool
integration tests, not comprehensively timed on screen.

Lucide QML IconImage already uses Qt's image cache, and native Quick Settings uses
cached glyphs. No new icon loader, image conversion, layout policy or animation
workaround was introduced. Quick Settings geometry and Workspace Layout dynamic
sizing, search, navigation and apply dispatch pass their existing live tests.

## Measurements

System: the current Hyprland Wayland session, 60 Hz internal display. Development
builds were used for instrumented GTK tests; production deployment uses the release
build. Baseline revision and sample values are in `popup-measurements.json`.

| Operation / timing boundary | Before | Final observed samples |
| --- | --- | --- |
| Output selector: click dispatch → GTK after-paint, 12 openings | 2.3–23.2 ms | 2.3–27.5 ms |
| Input selector: click dispatch → GTK after-paint, 12 openings | 2.2–18.5 ms | 2.3–16.6 ms |
| Quick Settings: request → visible widget, 11 warm openings | Not instrumented | 0.64–1.90 ms |
| Calendar: QML root/toggle → card capture | 66 ms, new engine | 24–42 ms, 8 cached reopens |
| Battery: QML root/toggle → card capture | 57 ms, new engine | 20–26 ms, 8 cached reopens |
| Calendar: process spawn → card capture | 160 ms | 193 ms cold |
| Battery: process spawn → card capture | 157 ms | 153 ms cold |
| Launcher: toggle → card capture, 4 cached reopens | Not instrumented | 28–37 ms |
| SSH Manager: toggle → card capture, 4 cached reopens | Not instrumented | 25–33 ms |
| Workspace Layout: toggle → card capture, 4 cached reopens | Not instrumented | 21–25 ms |
| Web Search: toggle → card capture, 4 cached reopens | Not instrumented | 16–19 ms |

The QML capture callback is an offscreen rendered-card measurement, **not**
compositor presentation, animation completion, or total shortcut/CLI-to-pixels
latency. Cached timings exclude the external `qs ipc` launcher. Baseline battery
and calendar could not reopen in the same engine because closing exited it.
The first selector opening includes GTK menu initialization; the later ones reuse
rows. GTK close tests assert immediate visibility/toggle reset, not physical
scanout time. No p99 or worst-case guarantee is established by these small samples.

Cold QML opening remains above 150 ms in some runs. Full keyboard-to-presented-frame
latency and physical Bluetooth connect/disconnect have not been verified. The
significant intermittent selector delay remains unproven, rather than being
attributed to animations or enumeration without evidence.

## CPU and memory

- Before: two notification daemons, combined RSS 221,568 KiB (216.4 MiB).
- After repeated installed Quick Settings/Notification Center toggles: one daemon,
  RSS 81,052 KiB (79.2 MiB), PSS 38,763 KiB. The approximate 137 MiB RSS reduction
  principally reflects removing the obsolete daemon; it is not a controlled
  before/after benchmark of widget allocations.
- Both before and after daemon samples recorded zero additional CPU ticks over
  five idle seconds. This is below the measurement resolution, not proof of zero
  CPU usage. One persistent audio subscription remains.
- Hidden cached Calendar and Battery each used about 74–75 MiB PSS including their
  tooltip helper (roughly 143–144 MiB RSS for each QML process, much of it shared).
  Each QML process recorded zero CPU ticks during a one-second hidden sample.
  These are temporary memory costs: the cache expires after 60 seconds. Battery
  refresh and profile-monitor processes were explicitly checked inactive while
  hidden. Tests accelerate the expiry to verify cleanup without waiting a minute.

## Validation and reproduction

Run opt-in GTK tests separately because GTK initialization belongs to one thread:

```sh
cargo test -- --test-threads=1
cargo test --bin arch gtk_device_selector_reopen_latency -- --ignored --nocapture --test-threads=1
cargo test --bin arch gtk_tooltip_guard_tracks_toggle_escape_and_outside_click -- --ignored --nocapture --test-threads=1
cargo test --bin arch gtk_quick_settings_geometry_menus_and_dismissal -- --ignored --nocapture --test-threads=1
cargo test --bin arch gtk_audio_events_reconcile_hotplug_and_defaults -- --ignored --nocapture --test-threads=1
python3 tests/qml/popup_latency.py --baseline
python3 tests/qml/popup_latency.py
python3 tests/qml/spotlight_lifecycle.py
python3 tests/qml/workspace_layout.py
python3 tests/icons/load_components.py
```

`--baseline` reads QML from Git HEAD. After committing these changes, use the
recorded baseline revision if remeasuring the old implementation. The audio-event
test temporarily adds virtual sink/source modules and changes defaults, restoring
them and unloading modules through an RAII guard even on test failure.

Results:

- Full Rust suite: 128 passed; eight opt-in tests excluded from that default run.
- Four relevant opt-in GTK tests passed separately. Coverage includes 24 timed
  dropdown opens, immediate reopen while a refresh is busy, unchanged row identity,
  eight output→input→parent close/reopen sequences, Escape controller and backdrop
  dismissal, geometry near screen edges, virtual hotplug while a selector is open,
  three external default-device switching cycles, and audio subscription shutdown.
- Battery/Calendar: nine captures each, interrupted departures, stale callbacks,
  hidden backend/grab checks and timed cache unload passed. Installed launchers
  each reopened four times with the same PID and one mapped popup.
- Launcher, SSH, Workspace Layout and Search: five captures each plus immediate
  open→close→open cancellation checks passed without executing actions.
- Installed Notification Center and Quick Settings each passed four toggle pairs.
- `qmllint` on all six changed surfaces, `cargo check`, release build, formatting,
  whitespace checks, and `arch check` (56 configuration/script files) passed. `cargo clippy --all-targets` completes with three
  pre-existing warnings in `src/workflows/hardware.rs` and `src/icons.rs`;
  strict `-D warnings` therefore remains blocked by those existing warnings.
- Cargo now explicitly lists the two real integration tests. The GTK3 tooltip
  module's included test file is no longer incorrectly built as an independent
  integration crate by automatic test discovery.
- Quickshell reports it was built against Qt 6.12.0 while installed Qt is 6.12.1.
  Existing theme initialization also emits undefined-property warnings, and the
  GTK system theme emits existing GTK4 CSS warnings. No package was installed or
  rebuilt. These environment issues remain and may affect intermittent behavior.

## Modified files

Runtime and deployment:

- `src/notify/quick.rs`, `src/notify/dbus.rs`, `src/notify/ui.rs`, `src/waybar/tooltips.rs`
- `src/waybar/battery.rs`, `src/waybar/calendar.rs`
- `src/workflows/compositor.rs`, `src/workflows/menus.rs`
- `.config/quickshell/{app_launcher,battery_menu,ssh_manager,waybar_calendar,web_search,workspace_layout}/shell.qml`
- `snapshot.json`

Validation and evidence:

- `Cargo.toml` and opt-in test additions in `src/notify/{quick,ui}.rs`
- `tests/native_desktop.rs`, `tests/qml/workspace_layout.py`
- `tests/qml/popup_latency.py`, `tests/qml/spotlight_lifecycle.py`
- `docs/performance/popup-latency.md`, `docs/performance/popup-measurements.json`
