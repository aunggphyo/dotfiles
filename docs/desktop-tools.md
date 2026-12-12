# Desktop tools

- **System monitor:** Run `arch top` or use the launcher or Quick Settings graph. Press F2 for layout preferences. See the [system monitor guide](arch-top.md).
- **Notifications:** Configure `arch notifyd` in `~/.config/arch/notifications/` and reload with `arch notify-client -R -rs`. A desktop install backs up and migrates the old configuration.
- **SSH Manager:** OpenSSH keys stay in their original files. Saved passwords and imported keys are encrypted in `~/.local/share/arch-ssh/hosts-v1.json` (under `$XDG_DATA_HOME` when it is an absolute path).
