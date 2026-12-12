# Cleanup Manager

Open Cleanup Manager with `arch clean`, the application launcher, or the trash button in Quick Settings. Use Up and Down to move, Space to select, Ctrl+A to select all available categories, Enter to review, and Escape to go back or close. The default selection excludes shell history. Shell history has a second confirmation view.

The CLI and the popup use the same Rust backend in [src/clean](../src/clean). The popup sends structured preview and cleanup requests over a child process pipe. Filesystem work stays outside the QML event loop. The installer deploys [Cleanup.qml](../.config/quickshell/spotlight_menus/Cleanup.qml) and an XDG desktop entry.

Shell review offers **Duplicates** and **All**. Duplicates keeps the newest exact match and preserves the retained record's timestamp and metadata. The GUI defaults to Duplicates. The CLI keeps its existing All default, with `--shell-mode duplicates` available for preview and execution. Both modes require the existing shell confirmation. Setup-specific and ambiguous history formats can make Duplicates unavailable.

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

## Rendering measurements

Measured on local Hyprland at 1920×1200, 60.002 Hz and scale 1.0. The fixture used 750 Cliphist entries and an 800 ms backend startup delay. Five cold samples per version used the shared Qt first-buffer trace and monotonic timestamps. Five warm samples invoked the CLI command against a retained test surface.

| Milestone | Before | After |
| --- | ---: | ---: |
| Cold first nonzero-opacity buffer, median | 189.0 ms | 170.8 ms |
| Cold time to full 463 px height, median | 1105.6 ms | 125.6 ms |
| Warm first nonzero-opacity buffer, median | No retained popup | 33.4 ms |
| Warm first-buffer range | No retained popup | 29.8–35.2 ms |

The old scan hid the list and summary until all metadata arrived. Its first frames were 113–114 px tall. The fixed list and reserved metric columns let the first buffer use the full height. Background results changed zero height values in the warm samples. The timed hover test recorded nine first-color updates with a median of 7.7 ms from Qt hover entry, and the captured steady frame intervals were generally 16–17 ms.

Quickshell retains the hidden component for one minute. The next open reuses metadata immediately and validates it with a fresh background scan. Enter starts a fresh review of the chosen scope before cleanup. Requests carry IDs so cancelled or older scans cannot overwrite newer metadata.

## Maintenance flags

`arch clean --backups` deletes Arch-generated user backups in the home
directory, including calendar and shell startup backups.
`arch clean --build` runs `cargo clean` in the Arch checkout. These two flags
can be combined with each other and accept `--dry-run` or `--yes`.
They are separate from the desktop categories and excluded from `--all`.

### Package caches and Node dependencies

```sh
arch clean --package-caches --node-modules --dry-run
arch clean --go-cache --cargo-cache --bun-cache
arch clean --npm-cache --pnpm-cache --yarn-cache
arch clean --node-modules --root /absolute/path/to/projects --dry-run
```

These are explicit CLI scopes. Combine them with other maintenance flags.
Execution prompts for confirmation or accepts `--yes`. The preview lists the
package commands and discovered dependency directories. Package commands run
after authorization. The combined package option reports and skips tools that
are unavailable on PATH.

- Go clears build, test, fuzz, and module caches at verified Go cache paths.
  [Go clean reference](https://pkg.go.dev/cmd/go/internal/clean)
- Cargo clears downloaded registry and Git caches under `CARGO_HOME` (default
  `~/.cargo`) while holding both Cargo cache locks. Credentials, installed
  binaries, toolchains, and project build output are preserved. `--rust-cache`
  is an alias for `--cargo-cache`.
  [Cargo cache locking](https://doc.rust-lang.org/nightly/nightly-rustc/cargo/util/cache_lock/index.html)
- Bun clears its package cache at a verified `install/cache` location. npm
  clears its package download cache. pnpm prunes unreferenced store entries
  using its native command. Yarn clears the Classic cache or the modern global
  mirror. Project-local Yarn caches are preserved.
  [Bun](https://bun.com/docs/pm/cli/pm), [npm](https://docs.npmjs.com/cli/cache/),
  [pnpm](https://pnpm.io/cli/store), [Yarn Classic](https://classic.yarnpkg.com/lang/en/docs/cli/cache/),
  [modern Yarn](https://yarnpkg.com/cli/cache/clean)
- `--node-modules` checks your home directory by default. Supply one or more
  absolute `--root` paths to search selected project trees or separately mounted
  drives that you own. Discovery skips hidden descendants, symlinks, mount
  boundaries, and directories owned by other users. Pass a hidden project
  directory directly to include it. Projects whose dependencies are removed
  may need a reinstall.

The desktop cleanup categories, system package caches, and global package
installations under hidden tool directories have separate scopes.
