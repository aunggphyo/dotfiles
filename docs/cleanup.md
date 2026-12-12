# Clean Manager

Open Clean Manager with `arch clean`, the application launcher, or the trash button in Quick Settings. Tab and Shift+Tab cycle through categories. Left and Right also switch categories. Use Up and Down to move between rows, Space to select a target, and Enter to review. Press Enter again to confirm. Escape closes the popup, returns from review, or requests cancellation during cleanup.

With Shell history selected, press D on its row to focus the **Duplicate only** checkbox. Space toggles the checkbox. Press D again to return to the row.

Selections persist across tabs. Clipboard, emoji, notification, and application cache cleanup start selected when available. Shell and project selections start off. The shell checkbox resets to **Duplicate only** on open. Review shows the selected targets and reports the estimated disk space. Results report confirmed removals and space where measurable.

## Project roots

The default project root is `~/Projects` when it exists. Set the absolute paths in `${XDG_CONFIG_HOME:-~/.config}/arch/clean.toml`.

```toml
project_roots = ["/home/me/Projects", "/home/me/work"]
```

Use a colon-separated `ARCH_CLEAN_PROJECT_ROOTS` environment variable to override that file, or pass repeatable `--root` arguments to override both for a CLI invocation. The resident popup inherits its environment from the desktop session and rereads the configuration file on scan.

Discovery traverses nested projects and workspace directories in the configured roots. It skips dependency trees during project discovery, omits hidden descendants and conventional vendor directories, and rejects links, mount boundaries, and roots outside the session user's home. Explicitly configured, eligible hidden project roots can be scanned. Project-wide build and dependency cleanup requires confirmation.

## Targets

| Tab | Scope |
| --- | --- |
| History | Cliphist's verified Bolt database, emoji usage, the Arch notification daemon's in-memory history, and the configured Zsh, Bash, or Fish history file. Application, search, wallpaper, and SSH history rows are unavailable because those Arch components have no separate history stores. |
| Packages | Bun and npm download caches, the pnpm store via native prune, Yarn Classic cache or the modern global mirror, Go module cache, redundant Cargo registry versions, old Pacman archives, and built package archives in yay and paru checkouts. |
| Build | Go build and test caches, Cargo targets, Next.js output, Turborepo caches, and Vite caches. Cargo target environment variables and simple Cargo, Next.js, Turbo, and Vite configuration values are used when a generated cache can be verified within a project root. |
| Projects | Top-level dependency directories per project or workspace. Nested copies inside a selected dependency directory are included once. |
| System | Arch wallpaper video previews and weather forecast cache, and verified PNGs in freedesktop thumbnail cache locations. |

Cargo keeps the newest verified stable release per package and registry, all prereleases and unverified entries, and versions found in discovered lockfiles. An unreadable or missing lockfile can make Cargo pruning unavailable. Package GC holds Cargo's cache locks. Registry indexes, Git dependencies, binaries, toolchains, credentials, and installation metadata stay intact. [Cargo cache locking](https://doc.rust-lang.org/nightly/nightly-rustc/cargo/util/cache_lock/index.html)

Pacman reads configured cache directories and obtains actual archive versions, including epochs, from package metadata. It keeps both the newest archive and the installed version. System-owned archives are reported without attempting privilege escalation. AUR cleanup covers build archives and preserves the checkouts and their sources.

pnpm determines its reclaimable entries at execution time. Go test cleanup expires cached results without directly reclaiming space. Modern Yarn cleanup targets the global mirror. Bun won't clear a cache containing global-store links because removing the store can break installed projects. Unverified or unsupported layouts are surfaced in the row details. Native cleanup uses the tool's user-level configuration and does not evaluate project scripts to infer arbitrary custom paths. [pnpm store](https://pnpm.io/cli/store), [Go cache commands](https://pkg.go.dev/cmd/go/internal/clean), [Yarn cache clean](https://yarnpkg.com/cli/cache/clean), [Bun cache commands](https://bun.com/docs/pm/cli/pm)

## CLI and deployment

```sh
arch clean --dry-run
arch clean --package-caches --node-modules --dry-run
arch clean --cargo-targets --vite-cache --root /home/me/work --dry-run
arch clean --node-modules --yes --confirm-projects
arch clean --shell --shell-mode duplicates --yes --confirm-shell
arch install --clean-manager --apply
```

A dry run lists recognized targets and reports measurable allocated bytes. Native store operations can report a cache scope without enumerating internal removals. The estimate deduplicates overlapping directories and only counts a hardlinked file when all its links are included in the measured selection. Confirmed filesystem savings use observed file allocations and can be lower when data is shared, retained, or unmeasurable. Native operations already in progress are allowed to finish when cancellation is requested.

`--all` selects the original desktop categories. `--backups` and `--build` remain explicit Arch checkout maintenance scopes. Existing package flags such as `--cargo-cache`, `--go-cache`, and `--pnpm-cache` use the same manager plans as the popup. `--clear-clipboard` includes the active clipboard and primary selection.

Zsh and Bash use the selected shell's configured absolute `HISTFILE` where it can be verified. Fish uses the configured history session and data directory. Duplicate cleanup preserves the newest original record and its timestamp, multiline data, and order. Untimestamped or ambiguous Bash files can be cleared in full after confirmation, since record boundaries are unavailable for duplicate cleanup. The CLI keeps its existing full-history default, and non-interactive shell cleanup requires `--confirm-shell`. The backend skips history when it detects a running interactive shell for the session home or another process holding the history file open. It checks the file again before publishing the replacement.

The scoped installer uses the existing snapshot and backup workflow to deploy the CLI, Clean Manager popup, and launcher. Full desktop installation also includes these files.

## Validation

The live keyboard fixture ran on nested Hyprland at 1.2× scale. Across five runs, the 560 × 446 logical-pixel card was already full size in the first nonzero-opacity frame and stayed fixed through tab changes and metadata updates.

| Milestone | Median |
| --- | ---: |
| Cold process launch to first rendered buffer | 176.5 ms |
| Warm open request to first rendered buffer | 25.8 ms |
| Cold launch to fixture metadata and estimated size | 176.7 ms |

Five release-build dry runs against a fixture with 12,000 files had a median of 30.2 ms, with a range of 27.0–44.7 ms. The estimate used allocated blocks and reported 49,152,000 bytes. A full five-tab dry run against the live home took 9.54 seconds and returned 39.61 GB in known estimates.
