Native lock screen
==================

`arch lockscreen` and Hypridle launch `arch __session-lock`. The complete lock UI,
eye toggle, arrow/Enter submission, wallpaper blur and authentication are written
in Rust under `src/lockscreen/`. No JavaScript, QML, Quickshell or browser is used
by the lock screen. SDDM's existing login theme is unchanged.

GTK renders the matching 420×48 input at the reference resolution, with an 8px
radius, the same colors, Lucide icons, 15px font and centered text. Its GSK render
node blurs the wallpaper inside the input boundary. The sizing follows the login
theme's scale rules. Submission clears and hides the password; authentication
makes the editor and both buttons inactive.

The existing `libgtk4-layer-shell` library provides the native Wayland
`ext-session-lock-v1` surfaces. The compositor covers every output, including
newly connected monitors, and keeps the session locked if the process crashes.
There is no IPC unlock operation. The single-instance file lock prevents duplicate
launches. Acquisition failures fall back to the installed Hyprlock.

Rust calls Linux PAM directly on worker threads, preserving UI responsiveness.
Passwords are held in zeroizing buffers and never passed through process arguments,
environment or IPC. Password authentication uses `/etc/pam.d/login`; fingerprint
runs independently through `.config/arch/lockscreen/pam/fingerprint`. Both require
PAM authentication and account checks to succeed before unlocking. Unknown or
repeated password prompts fail closed. Existing shutdown, reboot and suspend
controls remain native Rust commands.

Normal `arch install --apply` deploys the binary, PAM configuration and Hypridle
hook. Use `--config --apply` when packages are already installed. The previous
Hyprlock configuration remains available as a fallback.

Checks:

```sh
cargo test --offline --locked --bin arch lockscreen::auth
# Use a disposable nested compositor, distinct from WAYLAND_DISPLAY.
ARCH_LOCK_TEST_DISPLAY=wayland-2 cargo test --offline --locked --bin arch \
  native_input_and_pam_keep_session_locked_until_success -- --ignored
```

The graphical Rust test checks compositor lock confirmation, eye toggling,
arrow/Enter submission, disabled controls during authentication, PAM denial staying
locked and success unlocking. Isolated test policies use `pam_permit`/`pam_deny`
without submitting the user's password; these policies are never installed.
