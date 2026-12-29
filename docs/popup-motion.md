# Arch popup motion

The session starts a resident Quickshell instance for Spotlight, Search, Workspace Layout, Battery, Calendar, and Wallpaper Picker. It loads the hidden views asynchronously and shares their theme. Application Launcher runs in a separate resident instance. The Rust launcher uses GIO application-change events to refresh its model. SSH Manager opens on demand as a native GTK4 window. Wallpaper keeps the latest manifest per picker and output in memory, validates selections against each new scan, and sends previews for instantiated video tiles independently. The QML client ignores messages from a closed backend connection.

[PopupHeight.qml](../.config/quickshell/shared/motion/PopupHeight.qml) tracks the measured, target, presentation, and last valid heights. It commits geometry before mapping, applies data arriving before the first rendered frame directly, and retargets later changes from the current height over 140 ms with OutCubic easing. [SpotlightPopup.qml](../.config/quickshell/shared/SpotlightPopup.qml) and [AnchoredPopup.qml](../.config/quickshell/shared/motion/AnchoredPopup.qml) retain a steady Wayland backing surface and update the visible card and input region together. The visible frame opens with valid geometry. Opening and closing fades are 110 ms and 80 ms. Anchored popups use a four-pixel translation and release their input regions when closing. The GTK audio selectors resize inside the existing anchored panel. The notification center keeps its work-area geometry and reveals the media section within it.

Rofi reads complete dmenu snapshots before mapping. Its shared Rasi themes fit the initial row count and retain that viewport during filtering. Widths, fonts, row metrics, shortcuts, and native matching are preserved. The native Wayland Rofi window uses the Hyprland fade. The [connectivity update](connectivity.md) replaced the Waybar Wi-Fi and Bluetooth menu presentation after the measurements below.

## December 12 verification

First invocation of each live smoke-test series on the physical 1920×1200 output at 1.0× and 60.002 Hz. The monotonic timer starts at command dispatch and ends when Hyprland first reports the layer. The second series used the deployed changes after restarting the Quickshell host and the GTK service. The baseline GTK service was already warm. The warm column is a separate idle-desktop run, with three reopens per menu.

| Menu                 | First map before, ms | First map after, ms | Warm map after, median ms |
| -------------------- | -------------------: | ------------------: | ------------------------: |
| Application Launcher |                 46.3 |                50.4 |                      44.2 |
| Workspace Layout     |                213.9 |                66.8 |                      37.0 |
| Google Search        |                246.1 |                51.2 |                      36.1 |
| Emoji Picker         |                248.8 |                60.5 |                      65.9 |
| Clipboard History    |                 40.0 |                50.8 |                      74.9 |
| Wallpaper Effects    |                 49.0 |                90.5 |                      50.7 |
| Wallpaper Picker     |                179.6 |                44.5 |                      42.1 |
| Keyboard Shortcuts   |                 58.4 |               131.0 |                      43.5 |
| Monitor Layout       |                 49.8 |                53.4 |                      36.0 |
| Calendar             |                195.0 |                51.7 |                      43.1 |
| Battery              |                177.1 |                41.1 |                      34.4 |
| Quick Settings       |                 31.1 |               125.4 |                      37.5 |
| Notification Center  |                 30.9 |               128.1 |                      36.5 |
| Cleanup Manager      |                    — |                   — |                      43.0 |

The layer measurements include command startup and scheduling. An isolated first-buffer probe used 600 emoji and 750 clipboard entries with model delivery delayed by 350 ms. Median warm time from socket dispatch to the first Qt buffer with visible opacity was 28.7 → 23.9 ms for Emoji and 20.2 → 20.5 ms for Clipboard. Each warm opening began at its cached height of 347 or 469 logical px and stayed there when the unchanged response arrived. With a cold, delayed clipboard response, the 140 px loading card expanded to 469 px after receiving the model. Standalone cold Qt startup still exceeded 100 ms. Observed QML animation callbacks were commonly 16–17 ms apart. GTK audio selector first-paint samples ranged from 1.9–20.1 ms across 24 warm opens with the backend busy.

| Surface                                              | Exercised                                                                                                                                                                                                                                                                                                                                               |
| ---------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Launcher, Workspace Layout, Search                   | Open, filter, navigate, dismiss, and inspect chrome at DPR 1.0 and 1.2. A separate GIO fixture verified app additions and removals.                                                                                                                                                                                                                     |
| Emoji, Clipboard, Effects, Shortcuts, Monitor Layout | Live open, filtering, rapid handoff, and dismissal. Delayed emoji and clipboard fixtures exercised large models, empty states, and filesystem invalidation. Cleanup mutations used isolated Rust fixtures.                                                                                                                                              |
| Wallpaper Picker and Cleanup Manager                 | Inspected compositor captures. Tested three- and 30-tile wallpaper views, scrolling, selection via IPC, repeated reopen, and short CPU and disk load. Cleanup opened with retained category metadata. Under a short concurrent CPU and disk load, Wallpaper mapped in 37–79 ms, Emoji in 80–86 ms, Battery in 43–46 ms, and Quick Settings in 39–43 ms. |
| Battery and Calendar                                 | Live open, warm reopen, Escape, and GTK-to-QML handoffs at 1.0× and 1.2×. A delayed battery health update grew from 111 to 152 logical px over eight observed frames with fixed top and bottom anchors.                                                                                                                                                 |
| Quick Settings, audio selectors, Notification Center | Live open, Escape, and handoffs. GTK tests exercised selector opening during backend work, top and bottom anchoring, audio hotplug, and stable row identity.                                                                                                                                                                                            |
| Network and Bluetooth                                | Observed the native DBusMenu requests from both Waybar tray menus.                                                                                                                                                                                                                                                                                      |
| Rofi and Power                                       | Parsed the bundled Rasi files and opened window, file browser, run, and dmenu modes. Rendering probes showed the list viewport kept its initial top edge with the new filtering setting. Opened and dismissed the compositor-owned power menu.                                                                                                          |
| Overview and Expose                                  | Restarted both processes and opened from their normal commands without a fixed startup wait. In a two-sample run, standalone launch mapped in 212 and 214 ms, respectively.                                                                                                                                                                             |

Physical refresh-rate coverage was limited to 60 Hz. A temporary 2× headless output verified centered placement and Battery and Calendar positioning from explicit anchors on a second logical output. Native tray behavior and compositor-rendered animations depend on GTK3, Rofi, and Hyprland. The installed Quickshell build reported a Qt 6.12.0 versus 6.12.1 runtime mismatch. The 30 ms warm and 100 ms cold targets were met in some probes. Full command-to-frame latency, sustained load, and hover frame pacing remain unverified across every surface. Four live launcher hover samples changed compositor pixels 13.0–23.7 ms after virtual pointer dispatch.

## Modified files

<details>
<summary>Repository paths</summary>

- `.config/arch/notifications/style.css`
- `.config/hypr/configs/system_keybinds.lua`
- `.config/hypr/lua/startup.lua`
- `.config/hypr/rofi/config-layout.rasi`
- `.config/hypr/rofi/style.rasi`
- `.config/quickshell/app_launcher/shell.qml`
- `.config/quickshell/battery_menu/shell.qml`
- `.config/quickshell/overview/shell.qml`
- `.config/quickshell/qs_hyprview/modules/Hyprview.qml`
- `.config/quickshell/qs_hyprview/shell.qml`
- `.config/quickshell/shared/PopupTheme.qml`
- `.config/quickshell/shared/SpotlightPopup.qml`
- `.config/quickshell/shared/motion/AnchoredPopup.qml`
- `.config/quickshell/shared/motion/PopupHeight.qml`
- `.config/quickshell/shared/motion/PopupRows.qml`
- `.config/quickshell/shared/motion/PopupTransition.qml`
- `.config/quickshell/shared/popup_motion.json`
- `.config/quickshell/spotlight_menus/Cleanup.qml`
- `.config/quickshell/spotlight_menus/shell.qml`
- `.config/quickshell/wallpaper_picker/shell.qml`
- `.config/quickshell/web_search/shell.qml`
- `.config/quickshell/workspace_layout/shell.qml`
- `.config/waybar/calendar/calendar_rule.lua`
- `.config/waybar/calendar/shell.qml`
- `.config/waybar/style.css`
- `docs/popup-motion.md`
- `snapshot.json`
- `src/desktop/apps.rs`
- `src/desktop/mod.rs`
- `src/cli/mod.rs`
- `src/notify/motion.rs`
- `src/notify/quick/mod.rs`
- `src/notify/ui/mod.rs`
- `src/waybar/battery.rs`
- `src/waybar/calendar.rs`
- `src/workflows/menus.rs`
- `src/workflows/mod.rs`
- `src/workflows/runtime.rs`
- `src/workflows/session.rs`
- `src/workflows/spotlight.rs`
- `src/workflows/wallpaper.rs`
- `tests/native_desktop.rs`
- `tests/qml/popup_session.rs`
- `tests/qml/spotlight_chrome.rs`

</details>

## Earlier layout stability measurements

The December layout-fix probe ran on the local 1920×1200, 60.002 Hz Hyprland
output at scale 1.0. It used a monotonic clock from fresh process launch or
local socket dispatch to the first Qt buffer with nonzero opacity. Each model
response was held for 350 ms after the test socket connected, using a 600-emoji
catalog and a 750-entry clipboard fixture. Each version had one cold and three
warm samples per menu.

| Menu              | First card height before → after | Warm first buffer, median before → after | Cold first buffer before → after |
| ----------------- | -------------------------------: | ---------------------------------------: | -------------------------------: |
| Emoji Picker      |         176–177 → 347 logical px |                           13.0 → 21.6 ms |                 183.2 → 196.9 ms |
| Clipboard History |             140 → 469 logical px |                           14.5 → 16.7 ms |                 166.8 → 185.2 ms |

The previous first buffers showed an empty one-row body. On warm opens the
new first buffer contained the cached model at its final height. The delayed
reply produced zero height transitions in all six warm samples. On cold
opens the reserved geometry matched the loaded fixture. Steady opening
frames commonly arrived 16–17 ms apart. These measurements establish a
geometry fix. Cold process startup still exceeded 100 ms.

A separate live check exercised Spotlight toggles, search filtering, recent
emoji invalidation, empty history, battery/calendar handoffs, Quick Settings,
Notification Center, and both audio device selectors. The centered card
stayed within half a logical pixel of the same center through measured emoji
heights of 142, 177, and 203 px. The nine shared Spotlight chrome checks ran
at device pixel ratios 1.0 and 1.2. A delayed battery fixture contracted from
152 to 111 logical px. Each of its nine observed resize frames retained the
anchor and backing height, in both the top and bottom configurations. The
display exposes one physical monitor
and one refresh rate. Native Waybar tray menu geometry is owned by GTK3 and
the tray providers.

## Earlier motion measurements

Measured on the 1920×1200 laptop panel at scale 1.2 and 60.002 Hz. A monotonic clock measured from invocation of the same Arch commands used by the shortcuts and modules until Hyprland reported the layer. Repeated samples were taken with brief pauses between closing and reopening. For processes that have a retained warm state, the warm medians exclude the first cold invocation. The old Emoji Picker and Clipboard History launched a new Qt process every time.

| Component            | Before, median ms | After, median ms |
| -------------------- | ----------------: | ---------------: |
| Application Launcher |              73.5 |             43.1 |
| Google Search        |              50.8 |             34.2 |
| Emoji Picker         |             218.1 |             41.3 |
| Clipboard History    |             211.3 |             42.8 |
| Battery              |              63.4 |             34.9 |
| Calendar             |              97.0 |             43.6 |
| Quick Settings       |              43.9 |             35.7 |
| Notification Center  |              61.5 |             41.3 |

A separate four-open, warm-launcher probe sampled a small region of the compositor output. Median detection of the first changed sample was 26.2 ms before and 22.8 ms after. This estimate depends on when the sampling client gets a frame. The same runs recorded four keyboard enters and four leaves on each version. Current Wayland frame callbacks commonly arrived 16–17 ms apart. The capture probe did not establish a before/after frame-drop rate.

Two traced warm Emoji Picker requests reached the socket dispatch at 16–18 ms, component connection at 18–21 ms, Rust model readiness at 19–22 ms, keyboard focus at 34–46 ms, and first Qt buffer at 46–52 ms. QML model readiness was logged at 48–60 ms. Enter animation completion was logged at 161–169 ms from command launch. The GTK audio selector test recorded 24 first-paint samples from 0.4 to 19.3 ms while the device backend was busy.

The 30 ms warm and 100 ms cold targets remain open for several components. Cold Quickshell launches commonly exceeded 150 ms in this session. The speed of process initialization varied noticeably between runs. The installed Quickshell also reported that it was built against Qt 6.12.0 and was running on Qt 6.12.1.

## Verification

Live tests opened the Spotlight menus, battery, calendar, power menu, Quick Settings, and Notification Center. The tests sent keyboard input and Escape through Wayland, checked mapped layers during switches, and ran the GTK audio selector, layout, and tooltip-grab tests. Network and Bluetooth menu requests were observed on the Waybar tray D-Bus interface, including the network submenu request. The launcher and notification daemon each used zero additional CPU ticks in a four-second idle sample, and each changed by 1 KiB of PSS. The test display exposed one monitor and one refresh rate. Multi-monitor operation, other refresh rates, and long-run memory behavior remain unverified.

Set `ARCH_POPUP_TRACE=1` in the Quickshell process environment to log request, map, focus, first-buffer, frame, and transition milestones. To correlate Rust IPC and Spotlight model stages, set `ARCH_NOTIFY_TRACE_FILE` to a writable trace path. Rust records `CLOCK_MONOTONIC` timestamps. A log collector can stamp the Qt lines with the same clock as it receives them. Set `ARCH_REDUCED_MOTION=1` in the popup process environment to disable client motion. Quickshell also observes the Hyprland animation preference, and GTK observes its toolkit preference.
