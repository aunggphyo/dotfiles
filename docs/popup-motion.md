# Arch popup motion

Shared timing and distance values live in [popup_motion.json](../.config/quickshell/shared/popup_motion.json). [PopupTransition.qml](../.config/quickshell/shared/motion/PopupTransition.qml) animates opacity, scale, and offset. [PopupHeight.qml](../.config/quickshell/shared/motion/PopupHeight.qml) commits a measured height before mapping and retargets later changes from the current presentation height over 150 ms with OutCubic easing. [SpotlightPopup.qml](../.config/quickshell/shared/SpotlightPopup.qml) centers the clipped card and its input region within a stable layer surface. [AnchoredPopup.qml](../.config/quickshell/shared/motion/AnchoredPopup.qml) grows the battery card away from the Waybar anchor. Calendar uses fixed geometry. GTK panels and audio selectors use the frame clock through [motion.rs](../src/notify/motion.rs). Input is enabled on opening and released when an exit starts.

The Quickshell launcher, SSH manager, workspace selector, and search use their initialized views over a local Unix socket. The Rust-backed Spotlight menus share one idle-expiring Qt instance and open a separate backend connection per request. The catalog, category indexes, and current projections stay in memory across openings. The clipboard preview is retained only when a Cliphist database can be watched. That watch observes metadata without reading the database. Cleanup signals and history changes invalidate the affected previews. Launcher and Spotlight views reconcile delegate keys instead of replacing the entire view model. Wallpaper still uses a process and model snapshot per session. Its first screen reserves the configured grid space while Rust publishes cached previews and generates uncached previews. Battery uses UPower events. SSH keeps its vault lock behavior across openings. Waybar tooltip suppression begins independently of popup presentation.

Hyprland delegates these layer animations to the popup clients through [scoped layer rules](../.config/hypr/configs/system_layer_rules.lua). GTK-to-Quickshell Waybar handoffs remove the outgoing GTK layer immediately because its later unmap can clear the incoming focus grab. Escape and other ordinary closes retain the exit animation. Rofi and wlogout use a compositor fade. Waybar's GTK3 tray menus, including network, Bluetooth, and their submenus, use themed row-color transitions and the compositor's native Wayland popup behavior. The shared client offsets and durations apply to Arch-owned surfaces.

## Layout stability measurements

The December layout-fix probe ran on the local 1920×1200, 60.002 Hz Hyprland
output at scale 1.0. It used a monotonic clock from fresh process launch or
local socket dispatch to the first Qt buffer with nonzero opacity. Each model
response was held for 350 ms after the test socket connected, using a 600-emoji
catalog and a 750-entry clipboard fixture. Each version had one cold and three
warm samples per menu.

| Menu | First card height before → after | Warm first buffer, median before → after | Cold first buffer before → after |
| --- | ---: | ---: | ---: |
| Emoji Picker | 176–177 → 347 logical px | 13.0 → 21.6 ms | 183.2 → 196.9 ms |
| Clipboard History | 140 → 469 logical px | 14.5 → 16.7 ms | 166.8 → 185.2 ms |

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

| Component | Before, median ms | After, median ms |
| --- | ---: | ---: |
| Application Launcher | 73.5 | 43.1 |
| Google Search | 50.8 | 34.2 |
| Emoji Picker | 218.1 | 41.3 |
| Clipboard History | 211.3 | 42.8 |
| Battery | 63.4 | 34.9 |
| Calendar | 97.0 | 43.6 |
| Quick Settings | 43.9 | 35.7 |
| Notification Center | 61.5 | 41.3 |

A separate four-open, warm-launcher probe sampled a small region of the compositor output. Median detection of the first changed sample was 26.2 ms before and 22.8 ms after. This estimate depends on when the sampling client gets a frame. The same runs recorded four keyboard enters and four leaves on each version. Current Wayland frame callbacks commonly arrived 16–17 ms apart. The capture probe did not establish a before/after frame-drop rate.

Two traced warm Emoji Picker requests reached the socket dispatch at 16–18 ms, component connection at 18–21 ms, Rust model readiness at 19–22 ms, keyboard focus at 34–46 ms, and first Qt buffer at 46–52 ms. QML model readiness was logged at 48–60 ms. Enter animation completion was logged at 161–169 ms from command launch. The GTK audio selector test recorded 24 first-paint samples from 0.4 to 19.3 ms while the device backend was busy.

The 30 ms warm and 100 ms cold targets remain open for several components. Cold Quickshell launches commonly exceeded 150 ms in this session. The speed of process initialization varied noticeably between runs. The installed Quickshell also reported that it was built against Qt 6.12.0 and was running on Qt 6.12.1.

## Verification

Live tests opened the Spotlight menus, battery, calendar, power menu, Quick Settings, and Notification Center. The tests sent keyboard input and Escape through Wayland, checked mapped layers during switches, and ran the GTK audio selector, layout, and tooltip-grab tests. Network and Bluetooth menu requests were observed on the Waybar tray D-Bus interface, including the network submenu request. The launcher and notification daemon each used zero additional CPU ticks in a four-second idle sample, and each changed by 1 KiB of PSS. The test display exposed one monitor and one refresh rate. Multi-monitor operation, other refresh rates, and long-run memory behavior remain unverified.

Set `ARCH_POPUP_TRACE=1` in the Quickshell process environment to log request, map, focus, first-buffer, frame, and transition milestones. To correlate Rust IPC and Spotlight model stages, set `ARCH_NOTIFY_TRACE_FILE` to a writable trace path. Rust records `CLOCK_MONOTONIC` timestamps. A log collector can stamp the Qt lines with the same clock as it receives them. Set `ARCH_REDUCED_MOTION=1` in the popup process environment to disable client motion. Quickshell also observes the Hyprland animation preference, and GTK observes its toolkit preference.
