use crate::common::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::{self, IsTerminal, Write},
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
};

const STATE_DIR: &str = ".local/state/dotfiles";

pub fn entries(repo: &Path) -> Result<Vec<Entry>> {
    let data: Manifest = read_json(&repo.join("snapshot.json"))?;
    if data.format != 1 {
        return fail("Unsupported snapshot format");
    }
    let mut seen = HashSet::new();
    let mut destinations = HashSet::new();
    for item in &data.files {
        valid_path(&item.path)?;
        if !seen.insert(&item.path) {
            return fail(format!("Duplicate path: {}", item.path));
        }
        if !destinations.insert(installation_path(Path::new(&item.path))) {
            return fail(format!("Duplicate installation destination: {}", item.path));
        }
        let src = repo.join(&item.path);
        check_parents(repo, &src)?;
        if let Some(link) = &item.link {
            if !is_link(&src) || fs::read_link(&src)? != Path::new(link) {
                return fail(format!("Symlink changed: {}", item.path));
            }
            if !src.canonicalize()?.starts_with(repo.canonicalize()?) {
                return fail(format!("Invalid symlink target: {}", item.path));
            }
        } else if is_link(&src)
            || !src.is_file()
            || item.sha256.as_deref() != Some(&hash(&src)?)
            || item.mode.is_none_or(|m| m > 0o777)
        {
            return fail(format!(
                "File changed or invalid: {}; run cargo run -- --seal after intentional edits",
                item.path
            ));
        }
    }
    Ok(data.files)
}
pub fn preflight(repo: &Path, target: &Path) -> Result<Vec<Entry>> {
    let files = entries(repo)?;
    for name in files
        .iter()
        .map(|e| installation_path(Path::new(&e.path)))
        .chain([
            Path::new(STATE_DIR).join("backups/.probe"),
            PathBuf::from(crate::desktop::INSTALL_PATH),
        ])
    {
        let dest = target.join(name);
        check_parents(target, &dest)?;
        if dest.is_dir() && !is_link(&dest) {
            return fail(format!(
                "Expected file, found directory: {}",
                dest.display()
            ));
        }
    }
    Ok(files)
}
#[derive(Debug, Serialize, Deserialize)]
pub struct JournalEntry {
    pub path: String,
    pub existed: bool,
}
pub fn clean_backups(target: &Path, apply: bool) -> Result<()> {
    let state = target.join(STATE_DIR);
    check_parents(target, &state.join(".probe"))?;
    if apply {
        match fs::remove_dir_all(&state) {
            Ok(()) => println!("Deleted {}", state.display()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => (),
            Err(err) => return Err(err.into()),
        }
    } else {
        println!("Would remove {} if present", state.display());
    }
    let project = repo();
    if apply {
        let status = Command::new("cargo")
            .arg("clean")
            .current_dir(&project)
            .status()?;
        if !status.success() {
            return fail(format!("cargo clean failed ({status})"));
        }
    } else {
        println!("Would run cargo clean in {}", project.display());
    }
    Ok(())
}

pub fn rollback(target: &Path, backup: &Path, journal: &[JournalEntry]) -> Result<()> {
    for item in journal.iter().rev() {
        valid_path(&item.path)?;
        let dest = target.join(&item.path);
        if exists(&dest) {
            fs::remove_file(&dest)?;
        }
        if item.existed {
            let saved = backup.join(&item.path);
            if is_link(&saved) {
                symlink(fs::read_link(&saved)?, &dest)?;
            } else {
                copy(&saved, &dest)?;
            }
        }
    }
    Ok(())
}
#[cfg(test)]
pub fn install(repo: &Path, target: &Path, apply: bool, portable: bool) -> Result<Option<PathBuf>> {
    install_snapshot(repo, target, apply, portable, None)
}

fn install_snapshot(
    repo: &Path,
    target: &Path,
    apply: bool,
    portable: bool,
    desktop_binary: Option<&Path>,
) -> Result<Option<PathBuf>> {
    let files = preflight(repo, target)?;
    println!(
        "{}: {} files -> {}",
        if apply { "Install" } else { "Preview" },
        files.len() + usize::from(desktop_binary.is_some()),
        target.display()
    );
    println!(
        "Monitor mode: {}",
        if portable {
            "automatic, preferred resolution, scale 1"
        } else {
            "saved eDP-1 settings (scale 1.2)"
        }
    );
    if !apply {
        crate::zen::preview(repo, target)?;
        println!(
            "No files changed. Add --apply to install; --portable-monitor for another machine."
        );
        return Ok(None);
    }
    let backup_root = target.join(STATE_DIR).join("backups");
    mkdir(&backup_root)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_millis();
    let backup = tempfile::Builder::new()
        .prefix(&format!("{stamp}-"))
        .tempdir_in(backup_root)?
        .keep();
    let mut journal = vec![];
    let outcome = (|| -> Result<()> {
        let destinations = files
            .iter()
            .map(|item| (installation_path(Path::new(&item.path)), Some(item)))
            .chain(desktop_binary.map(|_| (PathBuf::from(crate::desktop::INSTALL_PATH), None)));
        for (destination_path, item) in destinations {
            let dest = target.join(&destination_path);
            let existed = exists(&dest);
            if existed {
                let saved = backup.join(&destination_path);
                mkdir(saved.parent().unwrap())?;
                if is_link(&dest) {
                    symlink(fs::read_link(&dest)?, &saved)?;
                } else {
                    copy(&dest, &saved)?;
                }
            }
            journal.push(JournalEntry {
                path: destination_path
                    .to_str()
                    .ok_or("Non-UTF8 destination")?
                    .to_owned(),
                existed,
            });
            mkdir(dest.parent().unwrap())?;
            let Some(item) = item else {
                let binary = desktop_binary.expect("desktop binary is an installation source");
                let staged = tempfile::NamedTempFile::new_in(dest.parent().unwrap())?;
                copy(binary, staged.path())?;
                staged.persist(dest)?;
                continue;
            };
            let source = repo.join(&item.path);
            if is_link(&dest) {
                fs::remove_file(&dest)?;
            }
            if item.link.is_some() {
                let resolved = source.canonicalize()?;
                let link_destination =
                    installation_path(resolved.strip_prefix(repo.canonicalize()?)?);
                let link = relative(destination_path.parent().unwrap(), &link_destination);
                if exists(&dest) {
                    fs::remove_file(&dest)?;
                }
                symlink(link, &dest)?;
            } else {
                let data = fs::read(source)?;
                let content = if portable && item.path == ".config/hypr/UserConfigs/monitors.lua" {
                    b"-- Portable monitor fallback; saved configuration remains in the repository.\nhl.monitor({ output = \"\", mode = \"preferred\", position = \"auto\", scale = \"1\" })\n".to_vec()
                } else if Path::new(&item.path).starts_with("assets/wallpapers") {
                    data
                } else if let Ok(text) = std::str::from_utf8(&data) {
                    text.replace(
                        "@@DOTFILES_HOME@@",
                        target.to_str().ok_or("Non-UTF8 target home")?,
                    )
                    .into_bytes()
                } else {
                    data
                };
                fs::write(&dest, content)?;
                fs::set_permissions(dest, fs::Permissions::from_mode(item.mode.unwrap()))?;
            }
        }
        crate::zen::apply(repo, target, &backup, &mut journal)?;
        write_json(&backup.join("restore.json"), &journal)
    })();
    if let Err(error) = outcome {
        rollback(target, &backup, &journal)?;
        return Err(error);
    }
    println!(
        "Backup: {}\nLog out and select Hyprland to start the restored desktop.",
        backup.display()
    );
    Ok(Some(backup))
}

const OUTLINE_HELPER: &str = "/usr/local/lib/outline-vpn/outline-vpn";

fn install_outline_helper(repo: &Path) -> Result<()> {
    let build = Command::new("cargo")
        .current_dir(repo)
        .args([
            "build",
            "--release",
            "--locked",
            "--bin",
            "outline-vpn",
            "--message-format=json-render-diagnostics",
        ])
        .stderr(std::process::Stdio::inherit())
        .output()?;
    if !build.status.success() {
        return fail("Could not build the Outline helper.");
    }
    let mut executable = None;
    for line in build
        .stdout
        .split(|&c| c == b'\n')
        .filter(|s| !s.is_empty())
    {
        let message: serde_json::Value = serde_json::from_slice(line)?;
        if message["reason"] == "compiler-artifact" && message["target"]["name"] == "outline-vpn" {
            executable = message["executable"].as_str().map(String::from);
        }
    }
    let binary = executable.ok_or("Cargo did not report the Outline executable.")?;
    RealSystem.run(
        "sudo",
        &strings(&[
            "install",
            "-D",
            "-T",
            "-o",
            "root",
            "-g",
            "root",
            "-m",
            "0755",
            &binary,
            OUTLINE_HELPER,
        ]),
        None,
    )
}

fn remove_legacy_outline_helpers() -> Result<()> {
    let dir = Path::new(OUTLINE_HELPER).parent().unwrap();
    let mut args = strings(&["rm", "-f", "--"]);
    for name in ["up.sh", "down.sh", "vpn-up.sh", "vpn-down.sh"] {
        let path = dir.join(name);
        if fs::symlink_metadata(&path).is_ok() {
            args.push(path.to_string_lossy().into_owned());
        }
    }
    if args.len() > 3 {
        RealSystem.run("sudo", &args, None)?;
    }
    Ok(())
}

fn install_outline_polkit(repo: &Path) -> Result<()> {
    let source = repo.join(".config/polkit-1");
    for (name, directory) in [
        (
            "io.github.aunggphyo.outline.policy",
            "/usr/share/polkit-1/actions",
        ),
        ("49-outline-vpn.rules", "/etc/polkit-1/rules.d"),
    ] {
        RealSystem.run(
            "sudo",
            &strings(&[
                "install",
                "--compare",
                "--backup=numbered",
                "-T",
                "-o",
                "root",
                "-g",
                "root",
                "-m",
                "0644",
                name,
                &format!("{directory}/{name}"),
            ]),
            Some(&source),
        )?;
    }
    Ok(())
}

fn install_outline_env(repo: &Path, target: &Path) -> Result<()> {
    let destination = target.join(".env.vpn");
    if exists(&destination) {
        println!("Keeping existing {}", destination.display());
        return Ok(());
    }
    let mut source = fs::File::open(repo.join(".env.vpn.example"))?;
    let mut staged = tempfile::NamedTempFile::new_in(target)?;
    io::copy(&mut source, staged.as_file_mut())?;
    staged
        .as_file()
        .set_permissions(fs::Permissions::from_mode(0o600))?;
    staged.as_file().sync_all()?;
    match staged.persist_noclobber(&destination) {
        Ok(_) => println!("Created {} (mode 600).", destination.display()),
        Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => {
            println!("Keeping existing {}", destination.display())
        }
        Err(e) => return Err(e.error.into()),
    }
    Ok(())
}

#[cfg(test)]
mod outline_env_tests {
    use super::install_outline_env;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn outline_env_is_created_restrictively_and_existing_file_is_preserved() {
        let repo = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let example = include_str!("../.env.vpn.example");
        fs::write(repo.path().join(".env.vpn.example"), example).unwrap();

        install_outline_env(repo.path(), home.path()).unwrap();
        let env_file = home.path().join(".env.vpn");
        assert_eq!(fs::read_to_string(&env_file).unwrap(), example);
        assert_eq!(
            fs::metadata(&env_file).unwrap().permissions().mode() & 0o777,
            0o600
        );

        fs::write(&env_file, "private existing credentials\n").unwrap();
        install_outline_env(repo.path(), home.path()).unwrap();
        assert_eq!(
            fs::read(&env_file).unwrap(),
            b"private existing credentials\n"
        );
    }
}

pub fn which(name: &str) -> bool {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).any(|dir| {
        fs::metadata(dir.join(name))
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}
pub trait System {
    fn which(&self, name: &str) -> bool;
    fn is_arch(&self) -> bool;
    fn is_root(&self) -> Result<bool>;
    fn run(&mut self, command: &str, args: &[String], cwd: Option<&Path>) -> Result<()>;
}
pub struct RealSystem;
impl System for RealSystem {
    fn which(&self, name: &str) -> bool {
        which(name)
    }
    fn is_arch(&self) -> bool {
        Path::new("/etc/arch-release").exists()
            || fs::read_to_string("/etc/os-release").is_ok_and(|release| is_arch_release(&release))
    }
    fn is_root(&self) -> Result<bool> {
        let out = Command::new("id").arg("-u").output()?;
        if !out.status.success() {
            return fail("Cannot determine current user");
        }
        Ok(String::from_utf8(out.stdout)?.trim() == "0")
    }
    fn run(&mut self, command: &str, args: &[String], cwd: Option<&Path>) -> Result<()> {
        let mut cmd = Command::new(command);
        cmd.args(args);
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        let status = cmd.status()?;
        if !status.success() {
            return fail(format!("{command} failed ({status})"));
        }
        Ok(())
    }
}

pub(crate) fn is_arch_release(release: &str) -> bool {
    let fields: std::collections::HashMap<_, _> = release
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key, value.trim_matches('"').trim_matches('\'')))
        .collect();
    fields.get("ID").is_some_and(|id| *id == "arch")
        || fields
            .get("ID_LIKE")
            .is_some_and(|ids| ids.split_whitespace().any(|id| id == "arch"))
}
const WHITESUR_ICON_REPO: &str = "https://github.com/vinceliuice/WhiteSur-icon-theme.git";
const OH_MY_ZSH_REPO: &str = "https://github.com/ohmyzsh/ohmyzsh.git";

pub fn oh_my_zsh(target: &Path, apply: bool, sys: &mut impl System) -> Result<()> {
    let destination = target.join(".oh-my-zsh");
    check_parents(target, &destination)?;
    if exists(&destination) {
        if !destination.join("oh-my-zsh.sh").is_file() {
            return fail(format!(
                "{} exists but is not an Oh My Zsh installation; move it aside before retrying",
                destination.display()
            ));
        }
        println!("Using existing Oh My Zsh: {}", destination.display());
        return Ok(());
    }
    println!(
        "Oh My Zsh source: {OH_MY_ZSH_REPO} -> {}",
        destination.display()
    );
    if !apply {
        return Ok(());
    }
    if !sys.which("git") {
        return fail("Oh My Zsh requires git; install packages first.");
    }
    mkdir(target)?;
    let staging = tempfile::Builder::new()
        .prefix(".dotfiles-oh-my-zsh-")
        .tempdir_in(target)?;
    let checkout = staging.path().join("checkout");
    sys.run(
        "git",
        &strings(&[
            "clone",
            "--depth",
            "1",
            OH_MY_ZSH_REPO,
            checkout.to_str().ok_or("Non-UTF8 Oh My Zsh path")?,
        ]),
        None,
    )?;
    if !checkout.join("oh-my-zsh.sh").is_file() {
        return fail("Oh My Zsh checkout is missing oh-my-zsh.sh");
    }
    fs::rename(checkout, destination)?;
    Ok(())
}

fn install_whitesur_icons(target: &Path) -> Result<()> {
    if !which("git") {
        return fail("WhiteSur icons require git to fetch their source.");
    }
    let checkout = tempfile::Builder::new()
        .prefix("dotfiles-whitesur-icons-")
        .tempdir()?;
    let source = checkout.path().join("WhiteSur-icon-theme");
    let status = Command::new("git")
        .args([
            "clone",
            "--depth",
            "1",
            WHITESUR_ICON_REPO,
            source.to_str().ok_or("Non-UTF8 source path")?,
        ])
        .status()?;
    if !status.success() {
        return fail(format!("fetching WhiteSur icon source failed ({status})"));
    }
    let icon_dir = target.join(".local/share/icons");
    fs::create_dir_all(&icon_dir)?;
    let status = Command::new("bash")
        .arg(source.join("install.sh"))
        .args([
            "--dest",
            icon_dir.to_str().ok_or("Non-UTF8 icon path")?,
            "--name",
            "WhiteSur",
            "--theme",
            "default",
        ])
        .status()?;
    if !status.success() {
        return fail(format!("WhiteSur icon installation failed ({status})"));
    }
    Ok(())
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|s| (*s).into()).collect()
}
pub fn packages(apply: bool, helper: &str, build_home: &Path, sys: &mut impl System) -> Result<()> {
    if !["yay", "paru"].contains(&helper) {
        return fail("Choose yay or paru");
    }
    println!("Pacman: set ParallelDownloads = 10 and seed the mirrorlist if unconfigured.");
    let mut official = strings(crate::packages::OFFICIAL);
    let aur = strings(crate::packages::AUR);
    let bootstrap = !aur.is_empty() && helper == "yay" && !sys.which("yay");
    println!(
        "Official packages: {}\nAUR packages: {}",
        official.join(" "),
        aur.join(" ")
    );
    if !aur.is_empty() {
        println!(
            "AUR helper: {helper} ({})",
            if bootstrap {
                "will install from AUR"
            } else {
                "use existing installation"
            }
        );
    }
    if bootstrap {
        for p in ["git", "base-devel"] {
            if !official.iter().any(|s| s == p) {
                official.push(p.into());
            }
        }
        println!(
            "Yay bootstrap: install git/base-devel, clone https://aur.archlinux.org/yay.git, run makepkg -si as your user."
        );
    }
    if !apply {
        return Ok(());
    }
    if !sys.is_arch() {
        return fail("Package installation requires Arch Linux.");
    }
    if sys.is_root()? {
        return fail("Run the installer as your normal user.");
    }
    if !aur.is_empty() && helper == "paru" && !sys.which("paru") {
        return fail("Install paru first, or use yay for automatic installation.");
    }
    sys.run(
        "sudo",
        &strings(&["./.config/pacman/UpdateMirrors.sh", "--install"]),
        Some(&repo()),
    )?;
    let mut args = strings(&["pacman", "-Syu", "--needed"]);
    args.extend(official);
    sys.run("sudo", &args, None)?;
    if bootstrap {
        {
            let folder = tempfile::Builder::new()
                .prefix(".dotfiles-yay-")
                .tempdir_in(build_home)?;
            let checkout = folder.path().join("yay");
            sys.run(
                "git",
                &strings(&[
                    "clone",
                    "https://aur.archlinux.org/yay.git",
                    checkout.to_str().ok_or("Non-UTF8 build path")?,
                ]),
                None,
            )?;
            sys.run("makepkg", &strings(&["-si"]), Some(&checkout))?;
        }
        if !sys.which("yay") {
            return fail("Yay is still missing from PATH after installation.");
        }
    }
    if !aur.is_empty() {
        let mut args = strings(&["-S", "--needed"]);
        args.extend(aur);
        sys.run(helper, &args, None)?;
    }
    // These are the system network services used by the installed tray and
    // desktop. Enabling them here avoids requiring a separate manual step.
    sys.run(
        "sudo",
        &strings(&[
            "systemctl",
            "enable",
            "--now",
            "NetworkManager.service",
            "bluetooth.service",
        ]),
        None,
    )?;
    Ok(())
}

fn install_swaync_media(target: &Path) -> Result<()> {
    let helper = target.join(".config/swaync/build-media-progress.sh");
    if !helper.is_file() {
        return Ok(());
    }
    println!("Building and activating the configured SwayNC media timeline.");
    let status = Command::new("bash").arg(&helper).status()?;
    if !status.success() {
        return fail(format!(
            "SwayNC media timeline setup failed ({status}); see the build output above"
        ));
    }
    Ok(())
}

#[derive(Default, Debug)]
pub struct Options {
    pub apply: bool,
    pub dry_run: bool,
    pub packages: bool,
    pub packages_only: bool,
    pub development: bool,
    pub config_only: bool,
    pub portable: bool,
    pub interactive: bool,
    pub help: bool,
    pub helper: String,
    pub target: PathBuf,
}
pub fn parse(args: &[String]) -> Result<Options> {
    let mut opt = Options {
        helper: "yay".into(),
        target: home()?,
        ..Default::default()
    };
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--apply" => opt.apply = true,
            "--dry-run" => opt.dry_run = true,
            "--packages" => opt.packages = true,
            "--packages-only" => {
                opt.packages = true;
                opt.packages_only = true;
            }
            "--development" => opt.development = true,
            "--config-only" => opt.config_only = true,
            "--portable-monitor" => opt.portable = true,
            "--interactive" => opt.interactive = true,
            "--help" | "-h" => opt.help = true,
            "--target-home" | "--aur-helper" => {
                let value = it
                    .next()
                    .filter(|s| !s.starts_with("--"))
                    .ok_or(format!("Missing value for {flag}"))?;
                if flag == "--target-home" {
                    opt.target = absolute(value)?;
                } else {
                    opt.helper = value.clone();
                }
            }
            _ => return fail(format!("Unknown option: {flag}")),
        }
    }
    if !["yay", "paru"].contains(&opt.helper.as_str()) {
        return fail("Choose yay or paru.");
    }
    if opt.config_only && opt.packages {
        return fail("--config-only cannot be combined with package installation flags");
    }
    if opt.development && (opt.packages || opt.packages_only || opt.config_only) {
        return fail(
            "--development cannot be combined with desktop package or configuration flags",
        );
    }
    if opt.interactive && (opt.apply || opt.dry_run || opt.packages || opt.config_only) {
        return fail("--interactive cannot be combined with action flags");
    }
    Ok(opt)
}
pub fn ask(prompt: &str) -> Result<String> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut text = String::new();
    if io::stdin().read_line(&mut text)? == 0 {
        return fail("Cancelled: input closed. No changes made.");
    }
    Ok(text.trim().to_owned())
}
pub fn interactive(opt: &mut Options, mut ask: impl FnMut(&str) -> Result<String>) -> Result<bool> {
    println!(
        "\nPersonal Arch / Hyprland installer\n  1. Preview required packages and configuration (default)\n  2. Install the full desktop (packages, icons and configuration)\n  3. Install required packages only\n  4. Install configuration only\n  q. Quit"
    );
    let choice = ask("Choose [1]: ")?.to_lowercase();
    let choice = if choice.is_empty() {
        "1"
    } else {
        choice.as_str()
    };
    if choice == "q" {
        return Ok(false);
    }
    if !["1", "2", "3", "4"].contains(&choice) {
        return fail("Choose 1, 2, 3, 4 or q.");
    }
    opt.packages = ["1", "2", "3"].contains(&choice);
    opt.packages_only = choice == "3";
    opt.config_only = choice == "4";
    opt.apply = choice != "1";
    if !opt.packages_only {
        opt.portable = ask("Use automatic monitor settings for another machine? [y/N]: ")?
            .eq_ignore_ascii_case("y");
    }
    if opt.packages && opt.apply {
        let value = ask(&format!(
            "AUR helper (yay/paru; yay installs automatically if missing) [{}]: ",
            opt.helper
        ))?;
        if !value.is_empty() {
            opt.helper = value;
        }
        if !["yay", "paru"].contains(&opt.helper.as_str()) {
            return fail("Choose yay or paru.");
        }
    }
    if opt.apply {
        println!("Target home: {}", opt.target.display());
        if !opt.packages_only {
            println!("Existing configuration files will be backed up.");
        }
        if opt.packages {
            println!("Package installation affects this system.");
        }
        if !ask("Proceed? [y/N]: ")?.eq_ignore_ascii_case("y") {
            return Ok(false);
        }
    }
    Ok(true)
}
pub fn main(args: &[String]) -> Result<()> {
    let mut opt = parse(args)?;
    if opt.help {
        println!(
            "Usage: cargo run -- --install [--interactive] [--dry-run | --apply]\n                             [--config-only | --packages | --packages-only | --development]\n                             [--aur-helper yay|paru] [--target-home PATH] [--portable-monitor]\nUse --development to preview or install optional developer tools."
        );
        return Ok(());
    }
    if opt.interactive || (args.is_empty() && io::stdin().is_terminal()) {
        if !io::stdin().is_terminal() {
            return fail("Interactive mode needs a terminal; use --dry-run or --apply instead.");
        }
        if !interactive(&mut opt, ask)? {
            println!("Cancelled. No changes made.");
            return Ok(());
        }
    }
    let repo = repo().canonicalize()?;
    let target = absolute(opt.target.to_str().ok_or("Non-UTF8 home")?)?;
    if target == Path::new("/")
        || repo.starts_with(target.join(".config"))
        || target.starts_with(&repo)
    {
        return fail("Unsafe target home");
    }
    let apply = opt.apply && !opt.dry_run;
    if opt.development {
        return crate::packages::development(apply);
    }
    entries(&repo)?;
    crate::validation::check(&repo)?;
    if !opt.packages_only {
        preflight(&repo, &target)?;
        if !opt.config_only {
            oh_my_zsh(&target, false, &mut RealSystem)?;
        }
    }
    if !opt.config_only && (opt.packages || apply || opt.dry_run) {
        if apply && target != home()?.canonicalize()? {
            return fail("Package installation cannot target a different home.");
        }
        packages(apply, &opt.helper, &home()?, &mut RealSystem)?;
        if !opt.packages_only {
            println!("Refresh the Pacman mirrorlist with Reflector.");
            if apply {
                RealSystem.run(
                    "sudo",
                    &strings(&["./.config/pacman/UpdateMirrors.sh"]),
                    Some(&repo),
                )?;
            }
        }
    }
    if !opt.packages_only {
        if !opt.config_only && !apply {
            println!(
                "WhiteSur icon source: {} -> {}/.local/share/icons",
                WHITESUR_ICON_REPO,
                target.display()
            );
        }
        if !opt.config_only && apply {
            println!("Installing WhiteSur Big Sur icons from upstream source.");
            install_whitesur_icons(&target)?;
            oh_my_zsh(&target, true, &mut RealSystem)?;
        }
        let install_outline = target == home()?.canonicalize()?;
        if install_outline {
            println!(
                "Outline: install {OUTLINE_HELPER}, sync the Polkit policy and rule for aungphyo, and initialize ~/.env.vpn if absent."
            );
            if apply {
                install_outline_helper(&repo)?;
                install_outline_polkit(&repo)?;
                install_outline_env(&repo, &target)?;
            }
        }
        let executable = std::env::current_exe()?;
        install_snapshot(&repo, &target, apply, opt.portable, Some(&executable))?;
        if apply && install_outline {
            remove_legacy_outline_helpers()?;
            install_swaync_media(&target)?;
        }
    }
    Ok(())
}
