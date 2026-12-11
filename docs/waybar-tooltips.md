Waybar popup tooltip suppression
===============================

Waybar's `tooltip` configuration is static. Custom JSON updates do not override
`tooltip-format`, and CSS cannot cancel GTK's hover timer. The Waybar-only GTK 3
module in `src/waybar/native/waybar_tooltips.rs` uses GTK's supported widget properties and
normal leave-event handling to hide the current tooltip and cancel its timer.
It preserves the existing tooltip markup and styles, including Calendar's
configured `tooltip: false`.

`src/build.rs` builds a separate Rust `cdylib` using `rustc`. The small GTK 3 FFI
boundary is in `src/waybar/native/gtk3.rs`; it links the existing GTK/GIO libraries without
adding crates or compiling C source. GTK 3 remains separate from the GTK 4 CLI.
The Rust executable embeds the module and installs it atomically under
`~/.local/lib/arch`. The native Waybar launcher sets `GTK_MODULES` for Waybar;
the systemd drop-in supports starting Waybar as a user service. Inherited copies
of the module do nothing in other applications.

Cargo selects `src/build.rs` through the package's `build` setting. All module
sources live under `src/waybar/native/`. Build once with `cargo build --release`,
then use `arch install --apply` (or `arch install --config --apply` when packages
are already installed). The installer includes the embedded module in its normal
backup and rollback journal; no separate compilation or copy step is needed.

Each Waybar exports `org.arch.Waybar.Tooltips.p<PID>` on the existing session bus.
Rust acquires a module-specific lease before presenting a popup; GTK acknowledges
only after suppression is applied. GTK4 hide signals release Notification Center
and Settings leases. Quickshell holds a Rust helper Process from readiness until
its panel becomes invisible, including departure animations. Power holds a lease
for wlogout's window/process lifetime. The bus owner's disappearance clears
leases after crashes. Tokens keep overlapping owners independent. Release leaves
the tooltip disarmed until a normal pointer entry with new pointer motion, so closing underneath the
pointer does not resurrect it. No polling or per-popup Waybar reload is used.

Native regression checks (requires a GTK display):

```sh
rustc --edition=2024 --test -D warnings src/waybar/native/waybar_tooltips.rs \
  -o /tmp/waybar-tooltip-test
/tmp/waybar-tooltip-test --nocapture
```

Check the active desktop by hovering Notifications, Battery, Settings and Power,
then opening each popup with its tooltip already visible and during the initial
hover delay. Try Escape, outside clicks and toggling, followed by leaving and
re-entering the module. Calendar should retain its disabled tooltip. Waybar's PID
must remain unchanged through these interactions. Loading a new module version
requires one deployment restart of Waybar; a new Rust daemon version likewise
requires restarting `arch-notify.service`.
