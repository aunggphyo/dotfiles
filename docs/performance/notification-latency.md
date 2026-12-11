# Notification latency and activation

Measured on the running Arch/Hyprland 0.57.2 session, 12 December 2026. The notification server is the existing **Rust/GTK daemon**, not a QML notification renderer. Quickshell and its existing integration remain unchanged. No runtime packages, daemon, visual settings, or sound files were added or changed.

## Findings and measurements

Cross-process timestamps use GLib's monotonic clock. Screenshot tracing records capture/encoding, save, notification submission, and clipboard stages. Daemon tracing records receipt, reply, widget readiness, GTK after-paint, and sound process startup. After-paint measures GTK frame completion, not physical scanout. Tracing is opt-in and disabled in the deployed service after measurements.

[Raw measurements](notification-measurements.json) and [comparison chart](notification-latency.html).

| Stage | Before | After | Interpretation |
|---|---:|---:|---|
| Same-scene grim capture/PNG encoding, 3 samples each | 96.53–100.96 ms | 51.66–54.88 ms | Controlled level 6 versus level 1 comparison; lossless pixels preserved |
| Live screenshot capture/encoding, 3 per version | 709.50–716.92 ms | 62.94–64.32 ms | Different live screen contents; do not interpret as a controlled speedup ratio |
| Save complete → daemon receipt | 21.46–25.45 ms | 1.39–1.99 ms | Native submission removes helper startup |
| Receipt → first paint, warm | 5.11–7.02 ms | 4.45–6.53 ms | Two warm samples per version |
| Receipt → first paint, first after restart | 52.83 ms | 107.29 ms | Cold GTK initialization varies; **100 ms target not consistently met** |
| Save → first paint, warm | 28.48–28.51 ms | 5.84–8.52 ms | Clipboard and sound completion are outside this path |
| Save → sound player spawned | 0.25–0.32 ms | 1.62–2.32 ms | Previously already asynchronous; daemon delivery adds a small hop. Not audible onset |
| Standalone sound onset on quiet output monitor | 87.83–98.93 ms | 87.82–87.95 ms | Three default paplay versus three `--latency-msec=20` samples; not a full screenshot/acoustic test |
| Existing-window activation | No body activation | 2.33–4.35 ms | Five live focus operations, including switching workspaces; state verified afterward |

The major screenshot bottleneck was **grim's default PNG compression**, especially on image-heavy content. File writes were only 0.18–0.67 ms. A controlled scene changed from 429,662 to 472,176 bytes with level 1, approximately 10% larger. A separate image-heavy comparison was roughly 19% larger. Compression work is reduced without changing image quality.

The former screenshot path started an `arch __screenshot-notify` process, which then started `notify-send`, established another bus connection, and listened for actions for about three seconds. That cost about 21–25 ms between save and daemon receipt. Its actions also stopped working from history after the helper exited. Native screenshot delivery now uses the daemon's existing bus connection and retains the contextual actions there.

Ordinary `arch sound` used the generic process-launch helper's **100 ms startup-observation sleep**. Screenshot sound already used the asynchronous spawn path; that sleep was not its bottleneck. Sound files are unchanged: the screenshot file has approximately 62–65 ms of leading silence before detectable audio. Pulse sample-cache experiments saved less than 1 ms, so no new audio connection/library or sample service was introduced. End-to-end screenshot sound onset could not be isolated in the final run because other application audio was playing; those contaminated readings were discarded. No acoustic target is claimed.

Raw notification image bytes previously copied with notification clones and were scaled on the UI thread. They now share immutable bytes, validate their dimensions/stride, and scale on GIO's worker pool. A revision guard discards outdated image work. First-card GTK initialization remains a measured limitation; notification acknowledgement and sound scheduling happen before that construction.

## Delivery and event audit

- Screenshot success follows a successful file save. Native notification submission happens before clipboard transfer and post-capture commands. Save/capture failures produce no success notification or sound. Clipboard failure can still report its own error after the image has been saved.
- Sound work starts immediately on the existing GIO worker pool; child completion is reaped off the UI thread. Paths are cached with a 32-entry bound. Overlapping explicit feedback of the same sound is coalesced; each distinct screenshot notification requests one sound.
- Shared workflow notification helpers and volume/microphone/brightness OSD submission now call the existing notification service directly. Airplane mode uses this path too. Existing `notify-send` fallbacks remain for unavailable services. Ambiguous timeouts never trigger a duplicate fallback.
- Battery/charging and power-profile watchers, Bluetooth/network applets, clipboard, wallpaper, recording, and application notifications were inspected through their existing entry points. Existing workflow producers use the shared helper; external applets/applications use the standard notification endpoint. No speculative event sources, new sound defaults, or background polling were added. Recording/clipboard paths without an existing notification were not given new notifications.
- Volume, microphone, and brightness remain transient, including replacement/synchronous tags, DND bypass where already configured, and zero persistent-history/count impact. Transient metadata is retained only for its popup lifetime so its existing actions can work.
- The daemon returns its D-Bus reply and schedules playback before constructing cards. Large raw image processing is asynchronous. Icons, layouts, close-button hover behavior, animations, history design, and QML remain unchanged.

## Application activation

Body clicks first invoke the application's advertised `default` action. Explicit action buttons and the hover close button have independent event handling; they do not also activate the application. Provided activation tokens are preserved and emitted before ActionInvoked. Native screenshot bodies retain their contextual file actions and never try to focus a guessed application.

Otherwise identity comes from a verified desktop entry, explicit application ID, and the actual D-Bus sender PID. Matching uses exact compositor class/initialClass or verified process identity, including process start time to reject reused PIDs. Display names and notification titles never select executables. With multiple matching windows, the sender's window is preferred, then the most recently focused mapped window.

Already mapped windows are revalidated by exact address and focused with existing Hyprland IPC. Their workspace, size, and tiled/floating state are preserved. No new process is launched.

For a hidden application, activation tries a uniquely matching StatusNotifierItem, then an already owned `org.freedesktop.Application` endpoint declared by its desktop entry. Tray discovery requests only `Id`, not potentially large icon pixmaps. A compositor event subscription is established **before** activation. Window snapshots run on workers, only initially and after relevant window events; there are no sleep-based discovery loops. Once the matching window appears, its exact address receives floating, workspace, size, centering, and focus operations. Geometry accounts for active-monitor origin, scale, rotation, and reserved areas. The restored size is preserved within usable bounds. Existing visible windows are never converted to floating.

If a verified native executable is not running, GIO asynchronously launches its desktop entry and waits for window events, preserving ordinary compositor rules. Known-running apps without a supported restore endpoint are left unchanged. Generic launch wrappers cannot prove that a hidden app is absent, so they require a supported activation endpoint rather than risking a duplicate launch. Unknown identities only use an advertised default action; otherwise their card remains unchanged.

Requests are deduplicated by notification and canonical application identity. Window waiting is bounded to five seconds, with a six-second overall activation bound. Completion from an old card revision cannot dismiss a newer replacement. Successful activation closes Notification Center.

The protocol mechanisms follow the [notification specification](https://specifications.freedesktop.org/notification/latest-single/) and [StatusNotifierItem activation contract](https://specifications.freedesktop.org/status-notifier-item/latest/status-notifier-item.html). Tray restore support depends on the application.

## Validation and resource use

Passed:

- `cargo fmt --all -- --check` and `cargo clippy --bin arch -- -D warnings`.
- `cargo test --bin arch --test cli --test native_desktop`: 85 unit tests, 25 CLI tests, 20 native desktop tests; 11 opt-in tests skipped by the ordinary run. Includes capture failure, empty capture, save failure, command fallback, screenshot action handling, and clipboard ordering.
- `python3 tests/notifications/protocol_fixture.py`: two opt-in tests using a private D-Bus session, fake Hyprland command/event sockets, a fake tray item, application endpoint, file opener, and sound player. Tests current/other-workspace focus, multiple windows, SNI restore, D-Bus restore, cold launch, unknown identity, rapid duplicate requests, unsupported restore timeout, action/token preservation, OSD history/count, DND/suppress-sound, exactly one sound per screenshot, replaced-card races, and Open/Folder/Delete after popup expiry. Body/button/close routing is exercised for floating and history cards. The fixture uses existing Python GI; it installs nothing.
- `ARCH_NOTIFY_LIVE_TEST=1 cargo test --bin arch notification_live_existing_windows -- --ignored --nocapture`: five live focus operations, including existing windows on another workspace, with final workspace/address/floating-state checks and original focus restored.
- Repeated captures with the deployed release binary: all three saved, notified, painted, and copied successfully. GTK after-paint tracing measured cold and warm cards separately.

Controlled restoration fixtures completed SNI/D-Bus restoration in roughly 4–6 ms and cold launch in roughly 24 ms; rapid-click fixtures intentionally defer a window by 60 ms. These are protocol/geometry tests, **not real application's tray restoration timings**. Scaled, rotated, reserved-area and negative-origin monitor geometry was tested in the fixture. Physical multi-monitor restoration and individual tray applications were not exhaustively tested. Bluetooth reconnection, charging transitions, real recording, and every external application were not induced during validation.

Five-second idle samples read process CPU ticks and RSS: before 0.0% CPU / 200.0 MiB RSS; after 0.0% CPU / 77.4 MiB RSS. Both had only the existing `pactl subscribe` child. History/cache state differed, so this is **not evidence of a memory reduction**. No new idle timer, resident service, or permanent audio player was added. Cold frame latency, physical audio onset, unsupported tray endpoints, and wrapper-only desktop entries remain the practical limitations above.

The release binary was atomically installed to `/home/aungphyo/.local/bin/arch` and `arch-notify.service` restarted. Active notification configuration and repository design files remain identical; no configuration edits were needed for these Rust fixes. Profiling environment variables were removed and the service restarted after final measurement. QML was not modified, so there is no new QML syntax to validate.

## Modified files

- `src/notify/{activation,client,sound,trace}.rs`: identity/activation, native delivery, worker playback, opt-in monotonic tracing.
- `src/notify/{dbus,model,ui,mod}.rs`: routing, retained metadata, action lifetime/race handling, shared raw art and asynchronous scaling.
- `src/workflows/{capture,hardware,runtime,mod}.rs` and `src/controls.rs`: faster lossless capture, native helpers, sound scheduling, existing OSD semantics.
- `tests/{cli,native_desktop}.rs` and `tests/notifications/protocol_fixture.py`: isolated native-service fallbacks and protocol regressions.
- `docs/performance/notification-{latency.md,latency.html,measurements.json}`: measurements and limitations.

## Reproducing traces

Set `ARCH_SCREENSHOT_TRACE=1` and optionally `ARCH_SCREENSHOT_TRACE_FILE=/absolute/path` on a screenshot command. For daemon frame/sound/activation events, set `ARCH_NOTIFY_TRACE_FILE=/absolute/path` in the service environment and restart it. Both clocks use monotonic microseconds and can be correlated across processes. Keep trace files on a fast local filesystem; trace writes themselves add diagnostic overhead. Unset the environment and restart after profiling. `arch screenshot --now` captures immediately; `arch hyprshot -m output` intentionally includes interactive monitor selection and must not be timed as automatic capture latency.
