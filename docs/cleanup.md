# Cleanup Manager

Open Cleanup Manager with `arch clean`, the application launcher, or the trash button in Quick Settings. Use Up and Down to move, Space to select, Ctrl+A to select all available categories, Enter to review, and Escape to go back or close. The default selection excludes shell history. Shell history has a second confirmation view.

The CLI and the popup use the same Rust backend in [src/clean](../src/clean). The popup sends structured preview and cleanup requests over a child process pipe. Filesystem work stays outside the QML event loop. The installer deploys [Cleanup.qml](../.config/quickshell/spotlight_menus/Cleanup.qml) and an XDG desktop entry.

| Category | Verified storage and scope |
| --- | --- |
| Clipboard | The Bolt database reported by Cliphist inside its XDG cache or state directory. Cleanup deletes the listed IDs through Cliphist and keeps the database inode. Cliphist 0.7 has no pin records. Other clipboard stores stay outside scope. |
| Emoji | `${XDG_STATE_HOME:-~/.local/state}/rofi-emoji/usage`. The existing usage lock protects the reset. Artwork and other files in the same directory stay in place. |
| Applications | The launcher uses default alphabetical ordering and an in-memory app list. Arch has no separate launch-history store. |
| Search | Arch passes the query to the configured provider. Browser and external search data stay outside scope. |
| Notifications | The in-memory history held by `org.arch.Notify`. The daemon clears history and publishes the updated count over D-Bus while preserving DND and transient OSDs. There is no disk history to erase. |
| Wallpaper | Arch maintains currently applied wallpaper and effect settings. There is no separate selection-history store. |
| SSH | Saved hosts and the encrypted vault are under the existing SSH storage. There is no separate connection-history store. Cleanup never opens the vault. |
| Shell | The chosen Zsh or Bash history file, or the chosen Fish history session under the Fish data directory. Arch reads simple startup settings and exported overrides without running shell startup files. |
| Cache | Hash-named PNG files with a PNG header in `${XDG_CACHE_HOME:-~/.cache}/wallpaper-picker`, plus the verified Open-Meteo JSON in `~/.cache/open_meteo_cache.json`. |

A dry run reports counts and allocated disk bytes where they can be measured. Cliphist reuses freed database pages and may release zero filesystem bytes. Shell commands can span multiple lines, so cleanup reports allocated bytes for shell history and marks the command count unavailable.

Use `--clear-clipboard` to clear the active clipboard and primary selection in addition to history. `--include-pinned` is accepted for explicit selection, with no effect on the verified Cliphist backend. Changes to the database do not restart the selection watcher.

Use `--shell-type zsh|bash|fish` to select one shell. To resolve a dynamic Zsh or Bash path, export the shell's absolute `HISTFILE` when invoking the CLI. Zsh and Bash histories must have a history-like filename in the home or history directory, or an approved XDG state location. In other running shell sessions, clear their in-memory history or close them before confirming. Existing shells can rewrite old commands from memory because there is no common cross-shell invalidation API. Non-interactive shell cleanup requires both `--yes` and `--confirm-shell`.

Deletion stays within explicitly selected stores. The backend rejects symlinks, non-regular files, and multiply linked history targets, and skips cache entries it cannot verify. Current wallpapers, configs, credentials, saved hosts, fonts, installed icons, browser data, and developer backups stay outside desktop cleanup. Removing records does not guarantee physical erasure from a filesystem or its snapshots.
