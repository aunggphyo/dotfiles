# Arch

**Minimal. Native. Fast.**

A Rust-powered Hyprland desktop toolkit: one `arch` binary and configuration in `.config/`.

## Install

Requires Rust 1.89+, a system linker, GLib/GIO development libraries
(`base-devel`, `glib2`, `glib2-devel` on Arch), and the Qt 6 SDDM greeter.
Run without sudo:

```sh
./install.sh --online
```

Builds and installs `~/.local/bin/arch`, sets Zsh/Bash PATH, and installs the SDDM
theme with sudo. Existing files are backed up; SDDM is not restarted.
Open a new terminal, then run `arch --help`.

Omit `--online` for cached dependencies. Use `--no-sddm` to skip the theme or
`--no-path` to skip shell configuration. Desktop configs and packages are installed separately.

Apply the saved desktop configuration with `arch install --config --apply`.
In an active Hyprland session, this reloads Hyprland automatically after copying
configuration, before applying icon and file manager integrations. Dry runs and
installations into another home do not reload the current desktop.

See [SDDM instructions](.config/sddm/README.md) and [package list](src/install/packages.rs).
Desktop actions require their supporting tools. Set `ARCH_REPO` if the checkout moves.

### Application keyring

The desktop package installer includes GNOME Keyring and libsecret. Proton Pass
manages personal passwords. Proton Authenticator and other Secret Service clients
can store application keys through `org.freedesktop.secrets` on the user bus.
The desktop configuration directs D-Bus activation to Arch's
`gnome-keyring-daemon.service`, sharing the daemon used by its login socket.

After installation, sign out and sign back into Hyprland through SDDM using your
account password. Arch's SDDM PAM stack starts GNOME Keyring and unlocks the
login keyring when its password matches. With autologin, fingerprint-only login,
or a different keyring password, enter the keyring password when prompted.
An existing default collection separate from Login can also prompt for its own
password. After unlocking it, use **Try again** in Proton Authenticator if its
secure storage error is still open.

## Desktop settings

Run `arch settings` for desktop Quick Settings or `arch display` to open the monitor layout editor. Use `arch display --get` to read the focused monitor’s scale. Run `arch display --scale 1.2` to apply 1.2× scaling for the current session. For a saved layout, adjust and save the monitor configuration in the editor.

The overview reads Hyprland state on demand. The monitor and Lua watchers use inotify for configuration changes. Waybar streams battery and power-profile changes from the system bus, reads Fcitx over a persistent session-bus connection, and renders Cava output in the process that owns Cava. Wi-Fi blocking uses the Linux rfkill interface.

### SSH manager

Open the SSH popup with Super+C or `arch rofi-ssh-menu`. Enter connects to the selected host. Right-click a host, press Menu, or press Shift+F10 for its actions.

| Action | Shortcut |
| --- | --- |
| Edit selected host | F2 |
| Add host | F3 / Ctrl+N |
| Lock or unlock the vault | F4 / Ctrl+L |
| Duplicate selected host | F5 / Ctrl+D |
| Delete selected host | F8 / Ctrl+Delete |
| Open SSH settings | F9 / Ctrl+, |

Host creation and editing use a single inline form with a configurable default port (`22` by default). The manager reads named aliases from `~/.ssh/config` and its included files without modifying them. Profiles can use OpenSSH’s configured keys, an imported private key, or a stored password. Verify and enroll a new server’s host key in OpenSSH before connecting through the popup.

Settings, host details, and encrypted credentials live in `$XDG_DATA_HOME/arch-ssh/hosts-v1.json`, with `~/.local/share` as the default data home. The SSH settings page configures the default port, default username, preferred terminal, vault auto-lock timeout, lock-on-connect behavior, and master password updates. The master password is required to recover stored credentials.

## Runtime dependencies

Rust handles JSON, arithmetic, file traversal, configuration edits, URL encoding,
file locking, and Hyprland socket connections in-process. The package installer
no longer explicitly installs `jq`, `bc`, `socat`, `inotify-tools`, or `wofi` for
those workflows. Application search uses Rust/GIO with a Quickshell interface;
both overview shortcuts call `arch overviewtoggle`. No AGS fallback is used.
Display and keyboard brightness use sysfs without `brightnessctl` or `asusctl`.
The separate ASUS RGB/fan shortcuts still require `asusctl` on supported machines.

An `arch` command implemented in Rust can still need an external backend:

| Feature | Required backend |
| --- | --- |
| Launcher, search, overview, calendar | Quickshell / Qt; GLib/GIO for application discovery |
| Other interactive menus | Rofi |
| Volume, media, spectrum | pamixer, PulseAudio tools, Cava, PipeWire; MPRIS over GIO for metadata and playback |
| Network, Bluetooth, fingerprints | NetworkManager, BlueZ, fprintd and their clients |
| Wallpaper, colors, image processing | awww, Wallust, ImageMagick; mpvpaper for optional video wallpapers |
| Display arrangement, GTK settings | nwg-displays, nwg-look |
| Screenshots and clipboard | grim, slurp, swappy, wl-clipboard, cliphist |
| Weather and mirror updates | curl, Reflector |
| Configuration validation | Lua (`luac`), Zsh |

Do not uninstall a package just because Arch no longer calls it. For example,
UWSM uses `inotifywait` when available, NetworkManager and UWSM use libnewt,
`fzf-tmux` has a `bc` fallback, and `dunstctl` has a `jq` command. Python supports
multiple installed desktop applications. Legacy custom scripts outside the managed
snapshot can still use `socat` through `hypripc.sh`; keep it until those callers
are migrated too. Keep these packages when those consumers are needed. Yad remains
in Thunar checksum actions; DDC/CI control from ddcutil
is separate from sysfs brightness.

For local cleanup, inspect `/var/log/pacman.log`, installation manifests,
`pacman -Qi PACKAGE`, package-owned scripts, running services, and active user
configuration. Only consider packages reliably shown to have been introduced by
this dotfiles repository and fully replaced by verified native implementations.
Keep packages from the original OS installation, core utilities, kernels, drivers,
firmware, essential services, and anything with uncertain provenance. A package
appearing in this repository's manifest does not establish its original source.

Preview the exact removal set with
`pacman -R --print --print-format '%n %v' PACKAGE...`. Obtain explicit approval
before `sudo pacman -R PACKAGE...`; never remove dependencies recursively or
automatically clean up orphans. Abort if any unrelated or protected package
appears. The installer never removes system packages.

On the audited local machine, `wofi` was installed in the original `/mnt` OS
installation transaction on 2026-10-20, alongside Hyprland and UWSM. It remains
installed and protected, even though this toolkit no longer installs or calls it.

## Display brightness

`arch brightness --get` (or no arguments) prints the current integer percentage.
Use `--set 50`, `--inc [STEP]`, or `--dec [STEP]` to change it. Steps default to
5 percentage points. The legacy `get`, `inc`, and `dec` forms still work.
Percentages accept integers from 0 to 100; steps accept 1 to 100. Writes clamp
to 5–100%, rounded to hardware units with a minimum of one unit. `--set 0`
therefore selects the safe minimum, rather than switching the backlight off.
Coarse hardware may not represent every percentage or small step exactly.

Control uses only `/sys/class/backlight/`, with no external executables,
notifications, new Cargo dependencies, or additional packages. `--list` shows
devices in name order and marks the selected first device with `*`. All operations
use that same device; an invalid or inaccessible selected device produces an
error rather than silently controlling a different display. Reads require valid
`brightness`, `actual_brightness`, and nonzero `max_brightness` attributes.
Displayed percentages use `actual_brightness`, rounded to the nearest percent;
adjustments use `brightness` because hardware reporting can lag a write.

Existing Hyprland brightness bindings already use the native command. For a
Waybar custom module, use `"exec": "$HOME/.local/bin/arch brightness --json"`,
`"return-type": "json"`, `"format": "{}"`, and `"interval": 2`. JSON contains
`text`, `tooltip`, `percentage`, and `class`; the command emits one snapshot per
invocation. Changes are silent on success and errors go to stderr with a nonzero
exit status.

The kernel driver must expose a backlight device. External monitors that only
support DDC/CI, keyboard LEDs, and unsupported drivers are outside this command's
scope. The 5% floor prevents requesting zero but cannot guarantee visibility on
every panel. Writes need user access to the selected device's `brightness` file.
If access is denied, ask an administrator to configure a narrowly scoped
udev/logind policy for that device and session; Arch never invokes sudo or changes
permissions. Do not run the entire CLI as root for brightness control.
`arch brightnesskbd` also uses native sysfs, through `/sys/class/leds/`.
Its `--get`, `--inc`, `--dec`, `--cycle`, and `--toggle` commands retain their
existing behavior, including allowing the keyboard light to turn fully off.
Devices containing `kbd_backlight` in their name are discovered automatically;
the first in name order is selected. `KBD_BACKLIGHT_DEVICE` can select a specific
LED device by name (not a path). Keyboard controls require valid `brightness` and
`max_brightness` attributes and write permission for changes. ASUS devices work
when their kernel driver exposes this LED interface; no vendor-tool fallback is
invoked. Neither display nor keyboard brightness launches external commands.

## Fingerprints

Use `arch fingerprint --register --finger right-index-finger` to register a finger,
`arch fingerprint --list` to list registrations, and `arch fingerprint --verify` to
test the reader. Remove one with `arch fingerprint --delete --finger right-index-finger`,
or all registrations for your user with `arch fingerprint --delete --all`.
`arch fingerprint --fingers` lists finger names; `--user NAME` selects another account
subject to fprintd authorization. Requires `fprintd` and a supported reader.
These commands do not change PAM authentication settings.

## Screenshot feedback

The screenshot and hyprshot commands save the complete PNG atomically before
starting saved-file feedback or clipboard copying. Sound playback starts without
waiting for the player to finish. Saved-file notifications keep their Open/Delete
actions in a small native worker, so waiting for a click or notification expiry
does not hold up capture or sound. Clipboard copying waits only for wl-copy's
initial transfer; its background owner has no inherited output pipes to keep the
capture command open. Clipboard-only, raw output, annotation, delayed capture,
and silent-notification modes retain their existing behavior.

To inspect timings without changing normal output:

```sh
ARCH_SCREENSHOT_TRACE=1 ARCH_SCREENSHOT_TRACE_FILE=/tmp/arch-shot.log arch screenshot --now
```

Trace lines contain the process ID, stage duration, and elapsed microseconds
measured with Rust's `Instant`. The optional trace file includes the notification
worker's delivery acknowledgement and action-listener lifetime. The worker has
its own elapsed-time origin; compare per-stage durations within each process.
No trace file is written unless explicitly requested. Interactive selection and
requested 5/10-second delays are recorded separately from capture and feedback.

## Development

```sh
cargo fmt --check
cargo clippy --offline --locked --all-targets -- -D warnings
cargo test --offline --locked
```

After managed config edits, run `arch seal` and `arch check`.

## License and credits

[GPL-3.0-or-later](LICENSE). Configurations derive from LinuxBeginnings’
[Hyprland-Dots](https://github.com/LinuxBeginnings/Hyprland-Dots) and
[Arch-Hyprland](https://github.com/LinuxBeginnings/Arch-Hyprland).
Wallpapers belong to their respective authors.
