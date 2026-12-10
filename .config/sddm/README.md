# Eclipse Mountain for SDDM

A native Qt 6 greeter for Arch Linux. It uses SDDM’s account and session lists and starts with the last successful account and session when available. Select Hyprland from the session menu if another session is selected. The desktop session selector sits in the bottom-left corner. The bottom-right corner has a keyboard layout selector and an always-available on-screen keyboard button.

The theme reuses the original [Eclipse Mountain wallpaper](../../assets/hyprlock/eclipse-mountains.png) and [profile avatar](../../assets/hyprlock/profile-avatar.png) through relative asset symlinks. The installer materializes those same files in the installed theme. It scales the image proportionally to fill each display, with a centered crop only when needed for the aspect ratio. The inputs and selectors use the lock screen’s frosted pill surface, compact padding, and a steady 1px outline. Focus gently changes the fill; icon buttons use a soft background tint for hover and keyboard focus. These controls blur their small background areas on supported renderers. The software renderer uses translucent controls. The circular avatar uses the existing Hyprlock profile image on every renderer.

## Preview and install

From the repository root, with Arch’s `sddm`, `qt6-declarative` and `qt6-svg` packages installed:

```sh
sddm-greeter-qt6 --test-mode --theme "$PWD/.config/sddm/theme"
./target/release/arch install --sddm
```

`arch install --sddm` requests sudo when needed. Use `arch install --sddm --dry-run`
to preview without changing system files. The installer is native Rust and does
not require a shell script. Existing theme directories are retained in
`/usr/share/sddm/themes/.eclipse-backup-*`; changed SDDM configuration is saved
as `/etc/sddm.conf.eclipse-backup.*`. SDDM is not restarted.

Use Alt+F4 to exit the fullscreen test greeter. In test mode the greeter runs without a live SDDM daemon, so authentication and power actions are inactive.

The installer copies the theme and its assets into `/usr/share/sddm/themes/eclipse-mountain`, backs up an existing `/etc/sddm.conf` when changing it, and selects the theme for the next SDDM start. Use `./target/release/arch install --sddm --install-only` to copy the theme without selecting it. Restore the previous `Current` setting under `[Theme]` to switch back. Local display preferences such as `FontFamily` can be set in the installed `theme.conf.user`.

Press Tab and Shift+Tab to move between controls. Enter submits from the password field. Use the arrow keys in the account and session selectors, and Escape to close their menus.

The layout matches Hyprlock: a centered 12-hour clock with seconds, an uppercase date between separators, a borderless avatar, account name and password pill, with power controls at the bottom center. The controls share the Hyprlock theme’s pill outline, graphite fill, text colors, original power icons and separators. The default font is JetBrainsMono Nerd Font, matching the lock screen.

The Arch Linux logo is supplied by Arch Linux’s `filesystem` package.

The on-screen keyboard is a centered panel, at most 720px wide, with matching dark keycaps. It supports English letters, digits, Shift, symbols, spaces, selection replacement, Backspace, and Enter. It edits the focused username or password field without taking keyboard focus; Enter advances from username to password, then submits sign-in. Hide it with the chevron or keyboard button. Physical keyboards continue to use the selected system layout. The themed panel does not require Qt Virtual Keyboard.

Run the greeter interaction checks with Qt 6:

```sh
QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software /usr/lib/qt6/bin/qmltestrunner -input tests/qml
```
