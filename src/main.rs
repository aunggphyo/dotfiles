mod brightness;
mod bus;
mod common;
mod controls;
mod desktop;
mod fingerprint;
mod install;
mod snapshot;
#[cfg(test)]
mod tests;
mod toolkit;
mod waybar;
mod workflows;

const HELP: &str = "Arch — Minimal. Native. Fast.

Usage: arch <command> [options]

arch
├── settings                Open desktop settings
├── display                 Open display settings
│   ├── --get               Show focused monitor scale
│   └── --scale FACTOR      Set session scale (1.2 = 120%)
├── brightness              Control display brightness
│   ├── --get               Show current brightness
│   ├── --set PERCENT       Set brightness percentage
│   ├── --inc [STEP]        Increase brightness
│   ├── --dec [STEP]        Decrease brightness
│   ├── --list              List backlight devices
│   └── --json              Output brightness as JSON
├── volume                  Control audio
{volume_tree}
├── audio                   Audio tools
│   └── --visualizer        Render Cava input as Waybar JSON
├── airplanemode            Control Wi-Fi radio blocking
│   ├── --toggle            Toggle Wi-Fi radio blocking
│   ├── --on                Block Wi-Fi radios
│   ├── --off               Unblock Wi-Fi radios
│   └── --status            Show Wi-Fi radio blocking status
├── fingerprint             Register, verify and remove fingerprints
│   ├── --register          Register a finger; --finger NAME selects it
│   ├── --list              List registered fingerprints
│   ├── --verify            Test a fingerprint
│   ├── --delete            Delete --finger NAME or --all
│   └── --fingers           List finger names
├── calendar                Toggle the calendar
│   └── grid YEAR ZERO_BASED_MONTH
├── weather                 Print cached weather as Waybar JSON
├── desktop                 App discovery, themes and workspace helpers
│   ├── launcher-apps | rofi-apps | launch-app ID
│   ├── desktop-apps CATEGORY TERMINAL
│   ├── workspace-layout PATH WORKSPACE MONITOR LAYOUT
│   ├── popup-theme | wallpaper-list DIR MAP
│   ├── render-background SOURCE DEST RADIUS THEME OVERLAY
│   ├── url-encode VALUE
│   └── weather             Print cached weather as Waybar JSON
├── commands                List registered workflows
│   └── --json              Print the catalog as JSON
├── run NAME                Run a registered native workflow
├── install                 Install desktop components
│   ├── --sddm              Install and select the SDDM theme
│   ├── --binary            Preview CLI installation; --apply installs it
│   ├── --calendar          Install calendar integration
│   ├── --config            Deploy desktop configuration and CLI
│   ├── --packages          Install desktop packages only
│   ├── --dry-run           Preview desktop installation
│   └── --apply             Apply desktop installation with backups
├── mirrors                 Manage the Pacman mirror list (requires root)
│   ├── --update            Refresh mirrors with Reflector
│   └── --install           Seed mirror list and set ParallelDownloads
├── doctor                  Check dependencies and session status
├── check                   Validate snapshot and configuration syntax
├── update                  Capture active desktop into this checkout
├── seal                    Refresh snapshot checksums after config edits
└── clean                   Remove backups and Cargo build artifacts
    ├── --backups           Remove backups only
    ├── --build             Remove build artifacts only
    └── --dry-run           Preview cleanup

Examples:
  arch display --scale 1.2
  arch install --sddm
  arch install --binary --apply
  arch airplanemode --toggle

Use arch install --help for the full installation tree.
Use arch commands and arch COMMAND --help for other workflows.
ARCH_REPO overrides the build-time repository path.";

fn dispatch(args: &[String]) -> common::Result<()> {
    let rest = args.get(1..).unwrap_or_default();
    match args.first().map(String::as_str) {
        Some("calendar" | "--calendar") => waybar::calendar::main(rest),
        Some("install-calendar" | "--install-calendar") => waybar::calendar::install(rest),
        Some("desktop" | "--desktop") => desktop::main(rest),
        Some("commands") => workflows::list(rest),
        Some("airplanemode") => controls::airplanemode(rest),
        Some("brightness") => brightness::main(rest),
        Some("volume") => controls::volume(rest),
        Some("fingerprint") => fingerprint::main(rest),
        Some("weather") if rest.is_empty() => waybar::weather::main(),
        Some("audio-visualizer") if rest.is_empty() => waybar::audio::main(),
        Some("swaync-service") => workflows::system::swaync_service(rest),
        Some("__screenshot-notify") => workflows::screenshot_notification(rest),
        Some("install-binary") => toolkit::install_binary(rest),
        Some("__ssh-session") => workflows::ssh::connection::session(rest),
        Some("__ssh-init") if rest.is_empty() => workflows::ssh::init_vault(),
        Some("__ssh-ui") if rest.is_empty() => workflows::ssh::ui::serve(),
        Some("__session-start") => workflows::startup::start(rest),
        Some("doctor") if rest.is_empty() => toolkit::doctor(),
        Some("run") => toolkit::workflow(rest),
        Some("install" | "--install") => install::main(rest),
        Some("clean") => install::clean(rest),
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
            let tree = controls::VOLUME_TREE
                .lines()
                .map(|line| format!("│   {line}"))
                .collect::<Vec<_>>()
                .join("\n");
            println!("{}", HELP.replace("{volume_tree}", &tree));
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
    let argv0 = std::path::PathBuf::from(std::env::args_os().next().unwrap_or_default());
    let result = if argv0.file_name().is_some_and(|n| n == "arch-ssh-askpass") {
        workflows::ssh::connection::askpass(&argv0, args.first().map(String::as_str).unwrap_or(""))
    } else {
        dispatch(&args)
    };
    if let Err(error) = result {
        eprintln!("arch: {error}");
        std::process::exit(1);
    }
}
