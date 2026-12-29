mod brightness;
mod bus;
mod clean;
mod common;
mod connectivity;
mod controls;
mod desktop;
mod fingerprint;
mod icons;
mod install;
mod lockscreen;
mod notify;
mod snapshot;
#[cfg(test)]
mod tests;
mod toolkit;
mod update;
mod waybar;
mod workflows;

const HELP: &str = "Arch — Minimal. Native. Fast.

Usage: arch <command> [options]

arch
├── settings\tOpen desktop settings
├── display\tOpen display settings
│   ├── --get\tShow focused monitor scale
│   └── --scale FACTOR\tSet and save focused monitor scale (1.2 = 120%)
├── brightness\tControl display brightness
│   ├── --get\tShow current brightness
│   ├── --set PERCENT\tSet brightness percentage
│   ├── --inc [STEP]\tIncrease brightness
│   ├── --dec [STEP]\tDecrease brightness
│   ├── --list\tList backlight devices
│   └── --json\tOutput brightness as JSON
├── volume\tControl audio
{volume_tree}
├── audio\tAudio tools
│   └── --visualizer\tRender Cava input as Waybar JSON
├── airplanemode\tControl Wi-Fi radio blocking
│   ├── --toggle\tToggle Wi-Fi radio blocking
│   ├── --on\tBlock Wi-Fi radios
│   ├── --off\tUnblock Wi-Fi radios
│   └── --status\tShow Wi-Fi radio blocking status
├── fingerprint\tRegister, verify and remove fingerprints
│   ├── --register\tRegister a finger; --finger NAME selects it
│   ├── --list\tList registered fingerprints
│   ├── --verify\tTest a fingerprint
│   ├── --delete\tDelete --finger NAME or --all
│   └── --fingers\tList finger names
├── calendar\tToggle the calendar
│   └── grid YEAR ZERO_BASED_MONTH\tPrint the calendar grid for a month
├── sound\tManage notification sounds and previews
├── notifyd\tRun the native Rust notification daemon
├── notify-client\tControl notifications and stream Waybar status
├── weather\tPrint cached weather as Waybar JSON
├── ssh\tOpen or focus SSH Manager (Super+C)
│   └── manager [--add | --edit HOST | --sessions | --keys | --settings]\tOpen a manager view
├── desktop\tApp discovery, themes and workspace helpers
{desktop_tree}
├── commands\tList registered workflows
│   └── --json\tPrint the catalog as JSON
├── run NAME\tRun a registered native workflow
├── install\tInstall desktop components
│   ├── --sddm\tInstall and select the SDDM theme
│   ├── --binary\tPreview CLI installation; --apply installs it
│   ├── --calendar\tInstall calendar integration
│   ├── --config\tDeploy desktop configuration and CLI
│   ├── --overwrite\tReplace existing managed configuration files
│   ├── --packages\tInstall desktop packages only
│   ├── --skip-mirrors\tSkip the Reflector mirror refresh
│   ├── --dry-run\tPreview desktop installation
│   └── --apply\tApply desktop installation with backups
├── mirrors\tManage the Pacman mirror list (requires root)
│   ├── --update\tRefresh mirrors with Reflector
│   └── --install\tSeed mirror list and set ParallelDownloads
├── doctor\tCheck dependencies and session status
├── icons\tGenerate icon assets with the development feature
├── check\tValidate snapshot and configuration syntax
├── update\tApply the current checkout and preserve local edits
│   └── --refresh-mirrors\tRun Reflector during this update (skipped by default)
├── snapshot\tRebuild snapshot.json from repository files
├── capture\tCopy active desktop settings into this checkout
├── seal\tRefresh snapshot checksums after config edits
├── clean\tChoose cleanup targets in an interactive terminal menu
│   ├── --all\tSelect all desktop cleanup categories
│   ├── --backups\tDelete Arch-generated user backups
│   ├── --build\tRun cargo clean in the Arch checkout
│   ├── --package-caches\tClean Go, Cargo, Bun, npm, pnpm, and Yarn caches
│   ├── --node-modules\tRemove project node_modules under user-owned scan roots
│   └── --dry-run\tPreview without modifying anything
└── clean-dev\tManage development backups and build artifacts

Examples:
  arch display --scale 1.2
  arch install --sddm
  arch install --binary --apply
  arch airplanemode --toggle

Use arch install --help for the full installation tree.
Use arch commands and arch COMMAND --help for other workflows.
The installed CLI prefers ~/dotfiles. ARCH_REPO overrides the repository path.";

fn dispatch(args: &[String]) -> common::Result<()> {
    let rest = args.get(1..).unwrap_or_default();
    match args.first().map(String::as_str) {
        Some("calendar" | "--calendar") => waybar::calendar::main(rest),
        Some("install-calendar" | "--install-calendar") => waybar::calendar::install(rest),
        Some("__tooltip-guard") => waybar::tooltips::helper(rest),
        Some("__emoji-catalog") if rest.is_empty() => workflows::emoji_catalog(false),
        Some("__emoji-catalog") if rest == ["--model"] => workflows::emoji_catalog(true),
        Some("__session-lock") => lockscreen::main(rest),
        Some("battery-menu") => waybar::battery::main(rest),
        Some("connectivity") => connectivity::main(rest),
        Some("__connectivity") if rest.is_empty() => connectivity::serve(),
        Some("desktop" | "--desktop") => desktop::main(rest),
        Some("icons") => icons::main(rest),
        Some("commands") => workflows::list(rest),
        Some("airplanemode") => controls::airplanemode(rest),
        Some("brightness") => brightness::main(rest),
        Some("volume") => controls::volume(rest),
        Some("fingerprint") => fingerprint::main(rest),
        Some("weather") if rest.is_empty() => waybar::weather::main(),
        Some("audio-visualizer") if rest.is_empty() => waybar::audio::main(),
        Some("sound") => notify::sound::cli(rest),
        Some("notifyd") => notify::daemon(rest),
        Some("notify-client") => notify::client(rest),
        Some("__screenshot-notify") => workflows::screenshot_notification(rest),
        Some("install-binary") => toolkit::install_binary(rest),
        Some("__ssh-session") => workflows::ssh::connection::session(rest),
        Some("__ssh-init") if rest.is_empty() => workflows::ssh::init_vault(),
        Some("__ssh-ui") if rest.is_empty() => workflows::ssh::ui::serve(),
        Some("__ssh-connect") if rest.is_empty() => workflows::ssh::ui::serve_connection(),
        Some("__session-start") => workflows::startup::start(rest),
        Some("doctor") if rest.is_empty() => toolkit::doctor(),
        Some("run") => toolkit::workflow(rest),
        Some("install" | "--install") => install::main(rest),
        Some("clean") => clean::main(rest),
        Some("__clean-sizes") if rest.is_empty() => clean::print_sizes(),
        Some("clean-dev") => install::clean(rest),
        Some("update" | "--update") => update::run(rest),
        Some("snapshot") => snapshot::rebuild(rest),
        Some("capture" | "--capture" | "backup") => snapshot::capture(rest),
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
            let desktop_tree = format!("│   {}", desktop::HELP_TREE.replace('\n', "\n│   "));
            println!(
                "{}",
                common::align_help(
                    &HELP
                        .replace("{volume_tree}", &tree)
                        .replace("{desktop_tree}", &desktop_tree)
                )
            );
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
