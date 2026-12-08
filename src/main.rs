mod calendar;
mod common;
mod desktop;
mod install;
mod packages;
mod snapshot;
#[cfg(test)]
mod tests;
mod validation;
mod vpn;
fn dispatch(args: &[String]) -> common::Result<()> {
    match args.first().map(String::as_str) {
        Some("--outline") => vpn::outline::main(&args[1..]),
        Some("--vpn") => vpn::main(&args[1..]),
        Some("--calendar") => calendar::main(&args[1..]),
        Some("--install-calendar") => calendar::install(&args[1..]),
        Some("--desktop") => desktop::main(&args[1..]),
        Some("--install" | "install") => install::main(&args[1..]),
        Some("--clean-backups") => match &args[1..] {
            [] => install::clean_backups(&common::home()?, false),
            [flag] if flag == "--apply" => install::clean_backups(&common::home()?, true),
            _ => common::fail("Usage: cargo run -- --clean-backups [--apply]"),
        },
        Some("--update" | "update" | "backup") => snapshot::main(&args[1..]),
        Some("--seal" | "seal") if args.len() == 1 => snapshot::seal(&common::repo()),
        Some("--check" | "check") if args.len() == 1 => validation::check(&common::repo()),
        Some("--help" | "-h") | None => {
            println!(
                "Usage: cargo run -- <command> [options]\n\nCommands:\n  --outline   Outline VPN controls\n  --vpn       Tabbed VPN popup and Waybar integration\n  --calendar  Toggle the Waybar calendar\n  --install-calendar  Install only the calendar\n  --install   Preview or install packages and configuration; opens a menu in a terminal\n  --check     Validate bundled config and script syntax\n  --update    Back up active desktop configuration into this repository\n  --clean-backups [--apply]  Clean the entire ~/.local/state/dotfiles directory and Cargo build artifacts (preview by default)\n  --seal      Refresh checksums after intentional snapshot edits\n  --help      Show this help\n\nExamples:\n  cargo run -- --check\n  cargo run -- --install --dry-run --packages\n  cargo run -- --install --apply --packages\n  cargo run -- --update\n\nUse --install --help or --update --help for command options.\nThe separator -- passes arguments through Cargo to this tool."
            );
            Ok(())
        }
        _ => common::fail(
            "Unknown command or extra arguments; use --install, --update or --seal (cargo run -- --help)",
        ),
    }
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let result = dispatch(&args);
    if let Err(error) = result {
        eprintln!("Error: {error}");
        std::process::exit(1);
    }
}
