# Desktop tools

- **Notifications:** Configure `arch notifyd` in `~/.config/arch/notifications/` and reload with `arch notify-client -R -rs`. A desktop install backs up and migrates the old configuration.
- **SSH Manager:** Super+C, the SSH Manager launcher entry, and `arch ssh` open or focus the same native window. Use `arch ssh manager --sessions` to view terminals. OpenSSH keys stay in their original files. Saved passwords and imported keys are encrypted in `~/.local/share/arch-ssh/hosts-v1.json` (under `$XDG_DATA_HOME` when it is an absolute path).

## System blur and window opacity

Quick Settings reads Hyprland’s global blur switch and size. The size slider sets the native blur distance from 0 to 40 and preserves the pass count. Use the switch to disable blur without losing the selected size. Transparent applications and layers remain subject to their own blur requests and exclusions.

Window Opacity adjusts the background fills shared by Waybar, notifications, Quick Settings, and supported launcher and menu themes. Rofi reads its theme on the next launch. To opt an application into whole-window opacity, add a matching rule to your Hyprland user window rules, replacing the example class.

```lua
apply_window_rule({
  name = "example-window-opacity",
  match = { class = "^example-app$" },
  tag = "+arch-opacity",
})
```

Hyprland applies whole-window alpha to text and icons too. Leave applications untagged to retain their own opacity. Ghostty ships with an opaque background and blur disabled.

Use `arch changeblur --status` to inspect the current values, `arch changeblur --strength 12` to set the size, and `arch changeblur --opacity 75` to set the opacity percentage. Quick Settings and the CLI save changes under `$XDG_STATE_HOME/arch` (default `~/.local/state/arch`). Hyprland reads them on startup and reload.
