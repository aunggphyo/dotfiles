mod common;
mod controls;
mod desktop;
mod install;
mod snapshot;
#[cfg(test)]
mod tests;
mod toolkit;
mod waybar;
mod workflows;

const HELP: &str = "Arch — Minimal. Native. Fast.

Usage: arch <command> [options]

  install           Preview or install the Arch / Hyprland desktop
  install sddm      Install and select the bundled SDDM theme
  install-binary    Install this executable to ~/.local/bin/arch
  doctor            Report desktop dependencies and session status
  desktop           App discovery, launchers, themes and workspace helpers
  commands          List all desktop commands; --json prints the catalog
  airplanemode      Wi-Fi radio block: --toggle, --on, --off, --status
  brightness        Display brightness: --get, --inc, --dec
  volume            Audio controls (use --help for actions)
  weather           Print cached weather as Waybar JSON
  audio-visualizer  Render Cava input as Waybar JSON
  calendar          Toggle the calendar; grid YEAR ZERO_BASED_MONTH
  install-calendar  Install the calendar integration
  run               Compatibility spelling for a native desktop command
  check             Validate snapshot checksums and config/script syntax
  update            Capture active desktop configuration into this repository
  seal              Refresh checksums after intentional configuration edits
  clean-backups     Preview cleanup; --apply removes Arch state and build artifacts

Use arch install --help or arch update --help for options.
All desktop workflows are implemented in Rust as arch NAME [arguments].
Use arch commands to see all names and arch NAME --help for usage.
Legacy --command forms remain supported. ARCH_REPO overrides the build-time repository path.";

fn dispatch(args: &[String]) -> common::Result<()> {
    let rest = args.get(1..).unwrap_or_default();
    match args.first().map(String::as_str) {
        Some("calendar" | "--calendar") => waybar::calendar::main(rest),
        Some("install-calendar" | "--install-calendar") => waybar::calendar::install(rest),
        Some("desktop" | "--desktop") => desktop::main(rest),
        Some("commands") => workflows::list(rest),
        Some("airplanemode") => controls::airplanemode(rest),
        Some("brightness") => controls::brightness(rest),
        Some("volume") => controls::volume(rest),
        Some("weather") if rest.is_empty() => waybar::weather::main(),
        Some("audio-visualizer") if rest.is_empty() => waybar::audio::main(),
        Some("swaync-service") => workflows::system::swaync_service(rest),
        Some("install-binary") => toolkit::install_binary(rest),
        Some("doctor") if rest.is_empty() => toolkit::doctor(),
        Some("run") => toolkit::workflow(rest),
        Some("install" | "--install") => install::main(rest),
        Some("clean-backups" | "--clean-backups") => match rest {
            [] => install::clean_backups(&common::home()?, false),
            [flag] if flag == "--apply" => install::clean_backups(&common::home()?, true),
            _ => common::fail("Usage: arch clean-backups [--apply]"),
        },
        Some("update" | "--update" | "backup") => snapshot::main(rest),
        Some("seal" | "--seal") if rest.is_empty() => snapshot::seal(&common::repo()),
        Some("check" | "--check") if rest.is_empty() => {
            snapshot::validation::check(&common::repo())
        }
        Some("--version" | "-V") if rest.is_empty() => {
            println!("arch {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("--help" | "-h" | "help") | None if rest.is_empty() => {
            println!("{HELP}");
            Ok(())
        }
        Some(name) if workflows::lookup(name).is_some() => {
            workflows::execute(workflows::lookup(name).unwrap(), rest)
        }
        _ => common::fail("Unknown command or extra arguments; use arch --help"),
    }
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if let Err(error) = dispatch(&args) {
        eprintln!("arch: {error}");
        std::process::exit(1);
    }
}
