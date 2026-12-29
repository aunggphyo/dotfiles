//! Top-level command routing and help.
pub(crate) mod toolkit;

use crate::{
    clean, common, desktop,
    devices::{brightness, connectivity, controls, fingerprint},
    icons, install, lockscreen, notify, snapshot, waybar, workflows,
};

const HELP: &str = include_str!("help.txt");

pub(crate) fn dispatch(args: &[String]) -> common::Result<()> {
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
        Some("update" | "--update") => install::update::run(rest),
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
                        .trim_end()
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
