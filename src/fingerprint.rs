//! Fingerprint management through fprintd, with live enrollment prompts.
use crate::common::{Result, fail};
use std::{io, process::Command};

const FINGERS: &[&str] = &[
    "left-thumb",
    "left-index-finger",
    "left-middle-finger",
    "left-ring-finger",
    "left-little-finger",
    "right-thumb",
    "right-index-finger",
    "right-middle-finger",
    "right-ring-finger",
    "right-little-finger",
];
const HELP: &str = "Usage: arch fingerprint [action] [options]

fingerprint
├── --list                 List registered fingerprints (default)
├── --register             Register a fingerprint (--enroll also works)
├── --verify               Test a registered fingerprint
├── --delete               Remove fingerprints; requires --finger or --all
├── --fingers              List supported finger names
├── --finger NAME          Select a finger for registration, verification or deletion
├── --all                  Delete all registered fingerprints for the selected user
└── --user NAME            Select a user (default: current OS user)

Examples:
  arch fingerprint --register --finger right-index-finger
  arch fingerprint --list
  arch fingerprint --verify
  arch fingerprint --delete --finger right-index-finger
  arch fingerprint --delete --all

Requires fprintd and a supported reader. Registration defaults to right-index-finger.
Follow the scanner prompts; Ctrl+C cancels. fprintd handles authorization.
This manages fingerprints without changing login or sudo authentication settings.";

pub fn main(args: &[String]) -> Result<()> {
    if args
        .iter()
        .any(|arg| matches!(arg.as_str(), "--help" | "-h"))
    {
        println!("{HELP}");
        return Ok(());
    }
    let mut action = None;
    let mut finger = None;
    let mut user = None;
    let mut all = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--list" | "--register" | "--enroll" | "--verify" | "--delete" | "--fingers" => {
                let value = if arg == "--enroll" {
                    "--register"
                } else {
                    arg.as_str()
                };
                if action.replace(value).is_some() {
                    return fail("Choose one fingerprint action; use arch fingerprint --help");
                }
            }
            "--finger" => {
                let value = args.next().ok_or("Missing --finger name")?;
                if finger.replace(value.as_str()).is_some() || !FINGERS.contains(&value.as_str()) {
                    return fail("Invalid or repeated finger; use arch fingerprint --fingers");
                }
            }
            "--user" => {
                let value = args.next().ok_or("Missing --user name")?;
                if user.replace(value.as_str()).is_some()
                    || value.is_empty()
                    || value.starts_with('-')
                    || !value
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "_.-$".contains(c))
                {
                    return fail("Invalid or repeated --user name");
                }
            }
            "--all" if !all => all = true,
            _ => {
                return fail(format!(
                    "Unknown fingerprint option: {arg}; use arch fingerprint --help"
                ));
            }
        }
    }
    let action = action.unwrap_or("--list");
    if all && (action != "--delete" || finger.is_some()) {
        return fail("Use --all only with --delete, without --finger");
    }
    if finger.is_some() && matches!(action, "--list" | "--fingers") {
        return fail("--finger requires --register, --verify or --delete");
    }
    if action == "--delete" && !all && finger.is_none() {
        return fail("Choose --delete --finger NAME or --delete --all");
    }
    if action == "--fingers" {
        if user.is_some() {
            return fail("--fingers does not take --user");
        }
        println!("{}", FINGERS.join("\n"));
        return Ok(());
    }
    let current_user;
    let user = if let Some(user) = user {
        user
    } else {
        let out = Command::new("id").arg("-un").output()?;
        if !out.status.success() {
            return fail("Cannot determine the current OS user");
        }
        current_user = String::from_utf8(out.stdout)?.trim().to_owned();
        if current_user.is_empty() || current_user.starts_with('-') {
            return fail("Cannot determine the current OS user");
        }
        &current_user
    };
    let tool = match action {
        "--register" => "fprintd-enroll",
        "--verify" => "fprintd-verify",
        "--delete" => "fprintd-delete",
        _ => "fprintd-list",
    };
    let mut command = Command::new(tool);
    if action == "--delete" {
        // fprintd-delete takes each username before its optional finger selector.
        command.arg(user);
        if let Some(finger) = finger {
            command.args(["-f", finger]);
        }
    } else {
        let finger = if action == "--register" {
            Some(finger.unwrap_or("right-index-finger"))
        } else {
            finger
        };
        if let Some(finger) = finger {
            command.args(["-f", finger]);
        }
        command.arg(user);
    }
    // Inherit the terminal so scan instructions and Polkit prompts remain live.
    let status = command.status().map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            format!("{tool} is missing; install fprintd first")
        } else {
            format!("Cannot run {tool}: {error}")
        }
    })?;
    if !status.success() {
        return fail(format!(
            "{tool} failed ({status}); check the scanner output above"
        ));
    }
    Ok(())
}
