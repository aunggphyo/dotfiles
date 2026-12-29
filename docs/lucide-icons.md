# Arch Lucide icons

Arch-owned interface icons share official Lucide geometry. Application logos,
tray icons, desktop-entry icons, artwork, avatars, flags, branding and intentional
workspace symbols remain unchanged. **Wlogout keeps its original PNG icons.**

## Canonical registry

- [Manifest](../assets/icons/lucide/manifest.json): semantic mappings, legacy aliases,
  stable font codepoints, source hashes and renderer mappings.
- [Official SVG assets](../assets/icons/lucide/): 24 × 24 viewBox, 2-unit strokes,
  round caps and joins.
- Pinned upstream commit: `a0a9aa6f81ba6d9edce3d93eef9ca1326d24b3a0`.
- [License](../assets/icons/lucide/LICENSE): retain upstream ISC and applicable
  Feather MIT notices when updating assets.

Colors come from existing theme tokens and component states. Do not introduce a
separate icon palette or change interface spacing when replacing an icon.

## Rendering

| Consumer                   | Format                                                                                                              |
| -------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| Quickshell                 | Shared [LucideIcon.qml](../.config/quickshell/shared/LucideIcon.qml), cached native SVG rendering and theme tinting |
| Waybar and text icon slots | Generated Arch Lucide font; existing text font remains unchanged                                                    |
| Native GTK widgets         | Generated `arch-lucide-*-symbolic.svg` assets with expanded stroke contours                                         |
| mpv                        | Generated [Lua registry](../.config/mpv/arch-icons.lua), ASS vector contours                                        |
| SDDM greeter               | Generated [lucidepaths.js](../.config/sddm/theme/components/lucidepaths.js), native QML shapes                      |

GTK symbolic recoloring requires expanded outlines rather than raw stroke SVGs.
ASS likewise uses filled outline contours to preserve the official strokes.
Generated formats have no runtime conversion or network dependency.

## Regeneration and deployment

The development-only generator is implemented in [Rust](../src/icons/generate/mod.rs).
From the repository root:

```sh
cargo run --locked --features icon-generation -- icons generate
cargo run --locked -- seal
cargo run --locked -- check
```

Edit canonical assets and manifest mappings, then regenerate derived formats
rather than editing generated paths separately. Preserve stable codepoints and
update the pinned revision and license notices when upgrading upstream assets.
The optional conversion dependency is excluded from normal desktop builds.

Generation writes repository files only. Deployment uses the existing installer:

| Repository source     | Installed location under the target home |
| --------------------- | ---------------------------------------- |
| `assets/icons/`       | `.config/arch/icons/`                    |
| `.config/arch/fonts/` | `.local/share/fonts/`                    |

Build the updated CLI using the repository installation workflow before running
`arch install --apply`. Without `--apply`, configuration installation only previews
changes. Applied installation backs up overwritten files; snapshot capture maps
installed assets back to their repository source locations. Do not create a
repository `.local/` tree or manually copy generated assets into the active home.
The system SDDM theme uses its separate privileged installation workflow; never
restart the login manager just to refresh icon assets.

## Validation

Run checks from the repository root after changing the registry or generator:

```sh
cargo fmt --all -- --check
cargo test --locked
cargo test --locked --features icon-generation icons::generate
cargo test --test desktop icons::validate -- --include-ignored
cargo test --test desktop icons::qml_icons -- --ignored
cargo test --test desktop icons::gtk3 -- --ignored
cargo test --test desktop mpv::osc -- --ignored
cargo test --test desktop mpv::icons -- --ignored
```

Cargo runs the registry check by default. The opt-in rendering checks require the
relevant GTK, Qt, Lua, FFmpeg, and librsvg tools and a graphical session.
Check dynamic mute and battery states, semantic colors, clipping and alignment at
multiple display scales. Verify application-provided icons and wlogout stay
unchanged. See the [radius system](radius_system.md) for shared corner tokens.
