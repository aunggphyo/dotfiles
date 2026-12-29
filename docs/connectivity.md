# Arch connectivity popups and switches

Waybar's network and Bluetooth click targets open the same resident [Connectivity.qml](../.config/quickshell/shared/Connectivity.qml) surface. The bar displays the existing applets' themed status icons and hides their duplicate tray entries. NetworkManager and BlueZ own device state. The existing NetworkManager credential agent and Blueman pairing agent remain active. Network information, hidden-network setup, and Wi-Fi network creation use the existing NetworkManager dialogs. The popup releases its focus grab when handing off to an authentication dialog. Right-click opens the corresponding graphical settings application.

The [Rust worker](../src/devices/connectivity/mod.rs) subscribes to D-Bus updates, builds snapshots off the QML thread, and sends action completion together with refreshed state. Bluetooth discovery starts on request and releases its BlueZ session on close. Wi-Fi rows retain their order while hovered. The models preserve stable delegate identities across metadata changes. The [shared anchored popup](../.config/quickshell/shared/motion/AnchoredPopup.qml) provides opening, closing, geometry, and focus behavior. Tooltip suppression uses the existing Waybar lease.

[ToggleSwitch.qml](../.config/quickshell/shared/ToggleSwitch.qml) supplies the 32×16 soft rectangle switch for networking, Wi-Fi and Bluetooth. The [Notification Center stylesheet](../.config/arch/notifications/style.css) applies the same geometry and colors to the native GTK Do Not Disturb switch, which retains the toolkit's thumb animation and accessibility behavior. Credential replacement retains its checkbox. Power, language, audio and brightness controls retain their existing selection and slider behavior. The Airplane Mode keybinding controls Wi-Fi rfkill and has a separate state model from NetworkManager's Wi-Fi preference. It remains available as a command and keybinding. Wallpaper Effects remains a single-choice control.

## Docker bridges

The Networking switch still controls NetworkManager networking. The Wi-Fi switch still controls the wireless radio. Install the system service to keep Docker bridges unmanaged by NetworkManager and retain their gateways and routes across Networking toggles.

```sh
cargo build --release --locked
sudo ./target/release/arch install --docker-bridge --apply
```

The service starts with the local rootful Docker daemon. It reads Docker's local bridge networks at startup and when Docker reports network changes. It writes exact bridge names to `/run/udev/rules.d/90-arch-docker-bridges.rules`. The rules require a Linux bridge, so Wi-Fi, Ethernet, and bridges absent from Docker's network list remain outside their scope. Both Docker-generated and custom bridge names work. If NetworkManager registered a bridge before the Docker event arrived, the service also marks that device unmanaged through NetworkManager's API.

The service replaces the earlier POS-only rule if it still contains the installer-provided contents. No Compose changes are needed. An existing POS network named `br-pos-dev` can keep running with its current containers and volumes.

## Validation

- Opened both menus using their Waybar icons, toggled them off with the same icon, switched directly between them and verified outside-click and Escape dismissal.
- Inspected compositor captures at 1.0× and opened both popups at 1.2×. Explicit anchor requests mapped to a temporary 2× headless output, including a bottom anchor.
- Read the actual active Wi-Fi, saved settings, Ethernet and BlueZ device data. Verified live Bluetooth power off and on, and verified that closing the discovery session stopped the scan. Exercised a missing-device failure.
- Opened and dismissed the existing NetworkManager information, hidden-network and create-network dialogs without submitting changes. Verified that the popup gave focus to the hidden-network dialog.
- Used delayed fixtures for 40 Wi-Fi networks and 30 Bluetooth devices, including a Wi-Fi failure and successful off and on responses. Checked geometry across signal and theme updates and optional Bluetooth battery values.
- Verified that the Notification Center switch changed Do Not Disturb in the live backend. Spotlight chrome tests passed at both scales. The Rust suite passed 154 tests.

Tests did not disconnect the live Wi-Fi session, submit credentials, pair a new physical device, exercise a configured VPN, or suspend the workstation. Applet-based Wi-Fi dialogs currently use English DBusMenu labels. Other locales and authentication flows remain unverified.

## Timing

Measurements used a monotonic clock on the 60 Hz physical output. Pixel timings cover click dispatch and compositor capture. Layer timings end when Hyprland reports the layer.

| Surface   | Native tray click to pixels | Arch Waybar click to pixels | Arch warm command to layer | Arch cold command to layer |
| --------- | --------------------------: | --------------------------: | -------------------------: | -------------------------: |
| Network   |                     46.6 ms |                     78.5 ms |                    43.5 ms |                   366.9 ms |
| Bluetooth |                     47.0 ms |                     78.7 ms |                    42.7 ms |                   338.8 ms |

The warm columns are medians. Each cold measurement starts with the Quickshell host stopped. The additional Waybar command and layer mapping cost made the new path slower than the old tray path. The 30 ms warm and 100 ms cold targets remain open. No artificial opening or interaction delay was added.

## Modified files

- QML: `.config/quickshell/shared/Connectivity.qml`, `ToggleSwitch.qml`, `motion/AnchoredPopup.qml` and `.config/quickshell/spotlight_menus/shell.qml`.
- Desktop configuration: `.config/waybar/{modules,modulescustom,modulesgroups,popup.css,style.css}`, `.config/hypr/{configs/system_layer_rules.lua,lua/layer_rules.lua}`, `.config/arch/notifications/style.css`, and `snapshot.json`.
- Rust: `src/devices/connectivity/mod.rs`, `src/cli/mod.rs`, `src/desktop/popup_theme.rs`, `src/notify/quick/mod.rs`, and `src/workflows/{mod.rs,spotlight.rs}`.
- Tests: `tests/qml/{connectivity,popup_session}.rs`, `tests/cli.rs`, and `src/tests/desktop.rs`.
