# Desktop tools

- **Notifications:** Configure `arch notifyd` in `~/.config/arch/notifications/` and reload with `arch notify-client -R -rs`. A desktop install backs up and migrates the old configuration.
- **SSH Manager:** Super+C, the SSH Manager launcher entry, and `arch ssh` open or focus the same native window. Use `arch ssh manager --sessions` to view terminals. OpenSSH keys stay in their original files. Saved passwords and imported keys are encrypted in `~/.local/share/arch-ssh/hosts-v1.json` (under `$XDG_DATA_HOME` when it is an absolute path).
