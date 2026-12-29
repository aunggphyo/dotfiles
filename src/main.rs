mod clean;
mod cli;
mod common;
mod desktop;
mod devices;
mod icons;
mod install;
mod lockscreen;
mod notify;
mod snapshot;
#[cfg(test)]
mod tests;
mod waybar;
mod workflows;

use cli::dispatch;
use common::bus;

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
