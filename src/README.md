# Rust source map

Start at [main.rs](main.rs) for process startup and the SSH askpass entry point.
[cli/mod.rs](cli/mod.rs) routes built-in commands and delegates named workflows
to [workflows/catalog.rs](workflows/catalog.rs). The top-level help template
lives in [cli/help.txt](cli/help.txt).

| Area | Location |
| --- | --- |
| Shared paths, file operations, D-Bus helpers and font weights | [common](common/) |
| Brightness, connectivity, volume, airplane mode and fingerprints | [devices](devices/) |
| Application discovery, popup themes and workspace models | [desktop](desktop/) |
| Notification daemon, Quick Settings and sounds | [notify](notify/) |
| Bar modules and standalone GTK 3 code | [waybar](waybar/) |
| Authentication and lock screen | [lockscreen](lockscreen/) |
| Icon registry and optional asset generation | [icons](icons/) |
| Desktop commands, session management and SSH | [workflows](workflows/) |
| Deployment, package installation and updates | [install](install/) |
| Configuration capture and validation | [snapshot](snapshot/) |
| Cleanup commands and storage tools | [clean](clean/) |

Use a single Rust file for a leaf module. When it gains children, move its
entry point to `mod.rs` inside the module directory. Keep feature-specific
assets beside the code that embeds them.

[build.rs](build.rs) compiles the GTK 3 chooser and Waybar modules separately.
When moving their sources, update their relative imports and Cargo rebuild
paths together.

Keep unit tests with the code they exercise. [tests](tests/) contains tests
that share crate-private fixtures. [../tests](../tests/) contains integration
tests and standalone test harnesses.
