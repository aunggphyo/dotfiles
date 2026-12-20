# Cleanup CLI

Run `arch clean` in a terminal to open the cleanup menu. Use ↑↓ to move, Space to toggle a target, and Tab to select all targets. Esc closes the menu.

Enter previews all marked targets, or the focused target if nothing is marked. Type `yes` to proceed. Shell history and project cleanup require additional confirmation. The menu only removes duplicate shell commands and keeps the newest copy.

The background scan measures reclaimable space once per session. The footer counts overlapping targets once. A moving Braille spinner indicates a pending size estimate, `—` indicates a target without a menu estimate, and `≥` indicates a partial total. `Unknown` means the size cannot be determined in advance. `-` indicates a missing tool or insufficient write access. The preview reuses measured plans and cleanup rechecks the target scope before deleting anything.

Use `arch clean --help` to list flags. Running `arch clean` without a terminal also prints help. Use `arch clean --dry-run` to preview all desktop, cache, and project categories. Choose category flags to narrow the preview or run cleanup.

## Project roots

The default project root is `~/Projects` when it exists. Set the absolute paths in `${XDG_CONFIG_HOME:-~/.config}/arch/clean.toml`.

```toml
project_roots = ["/home/me/Projects", "/home/me/work"]
```

Use a colon-separated `ARCH_CLEAN_PROJECT_ROOTS` environment variable to override that file, or pass repeatable `--root` arguments to override both for a CLI invocation.

Discovery traverses nested projects and workspace directories in the configured roots. It skips dependency trees during project discovery, omits hidden descendants and conventional vendor directories, and rejects links, mount boundaries, and roots outside the session user's home. Explicitly configured, eligible hidden project roots can be scanned. Project-wide build and dependency cleanup requires confirmation.

## Targets

| Category | Scope                                                                                                                                                                                                                                                                                     |
| -------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| History  | Cliphist's verified Bolt database, emoji usage, the Arch notification daemon's in-memory history, and the configured Zsh, Bash, or Fish history file. Application, search, wallpaper, and SSH history rows are unavailable because those Arch components have no separate history stores. |
| Packages | Bun and npm download caches, the pnpm store via native prune, Yarn Classic cache or the modern global mirror, Go module cache, redundant Cargo registry versions, old Pacman archives, and built package archives in yay and paru checkouts.                                              |
| Build    | Go build and test caches, Cargo targets, Next.js output, Turborepo caches, and Vite caches. Cargo target environment variables and simple Cargo, Next.js, Turbo, and Vite configuration values are used when a generated cache can be verified within a project root.                     |
| Projects | Top-level dependency directories per project or workspace. Nested copies inside a selected dependency directory are included once.                                                                                                                                                        |
| System   | Arch wallpaper video previews and weather forecast cache, and verified PNGs in freedesktop thumbnail cache locations.                                                                                                                                                                     |

Cargo keeps the newest verified stable release per package and registry, all prereleases and unverified entries, and versions found in discovered lockfiles. An unreadable or missing lockfile can make Cargo pruning unavailable. Package GC holds Cargo's cache locks. Registry indexes, Git dependencies, binaries, toolchains, credentials, and installation metadata stay intact. [Cargo cache locking](https://doc.rust-lang.org/nightly/nightly-rustc/cargo/util/cache_lock/index.html)

Pacman reads configured cache directories and obtains actual archive versions, including epochs, from package metadata. It keeps both the newest archive and the installed version. System-owned archives are reported without attempting privilege escalation. AUR cleanup covers build archives and preserves the checkouts and their sources.

pnpm determines its reclaimable entries at execution time. Go test cleanup expires cached results without directly reclaiming space. Modern Yarn cleanup targets the global mirror. Bun won't clear a cache containing global-store links because removing the store can break installed projects. Unverified or unsupported layouts are surfaced in the row details. Native cleanup uses the tool's user-level configuration and does not evaluate project scripts to infer arbitrary custom paths. [pnpm store](https://pnpm.io/cli/store), [Go cache commands](https://pkg.go.dev/cmd/go/internal/clean), [Yarn cache clean](https://yarnpkg.com/cli/cache/clean), [Bun cache commands](https://bun.com/docs/pm/cli/pm)

## Examples

```sh
arch clean --dry-run
arch clean --package-caches --node-modules --dry-run
arch clean --cargo-targets --vite-cache --root /home/me/work --dry-run
arch clean --node-modules --yes --confirm-projects
arch clean --shell --shell-mode duplicates --yes --confirm-shell
```

A dry run lists recognized targets and reports measurable allocated bytes. Native store operations can report a cache scope without enumerating internal removals. The estimate deduplicates overlapping directories and only counts a hardlinked file when all its links are included in the measured selection. Confirmed filesystem savings use observed file allocations and can be lower when data is shared, retained, or unmeasurable.

`--all` selects the original desktop categories. `--backups` and `--build` remain explicit Arch checkout maintenance scopes. Existing package flags such as `--cargo-cache`, `--go-cache`, and `--pnpm-cache` remain available. `--clear-clipboard` includes the active clipboard and primary selection.

Zsh and Bash use the selected shell's configured absolute `HISTFILE` where it can be verified. Fish uses the configured history session and data directory. Duplicate cleanup preserves the newest original record and its timestamp, multiline data, and order. Untimestamped or ambiguous Bash files can be cleared in full after confirmation, since record boundaries are unavailable for duplicate cleanup. The CLI keeps its existing full-history default, and non-interactive shell cleanup requires `--confirm-shell`. The backend skips history when it detects a running interactive shell for the session home or another process holding the history file open. It checks the file again before publishing the replacement.
