//! Native icon deployment, mirror configuration and optional media builds.
use super::runtime::*;
use crate::common::{Result, fail, home, repo};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub fn whitesur(args: &[String]) -> Result<()> {
    let target = match args {
        [] => None,
        [flag, path] if flag == "--files-only" => Some(PathBuf::from(path)),
        _ => return fail("Usage: arch apply-whitesur [--files-only HOME]"),
    };
    let data = if let Some(target) = &target {
        target.join(".local/share")
    } else {
        env_path("XDG_DATA_HOME").unwrap_or(home()?.join(".local/share"))
    };
    let root = data.join("icons/WhiteSur-dark-color");
    fs::create_dir_all(&root)?;
    let mut contents="[Icon Theme]\nName=WhiteSur Dark Color\nInherits=WhiteSur-dark\nDirectories=places,mimes,devices,apps\n".to_owned();
    for (group, context) in [
        ("places", "Places"),
        ("mimes", "MimeTypes"),
        ("devices", "Devices"),
        ("apps", "Applications"),
    ] {
        let source = Path::new("/usr/share/icons/WhiteSur-dark")
            .join(group)
            .join("scalable");
        if target.is_none() && !source.is_dir() {
            return fail("Install whitesur-icon-theme before deploying icons");
        };
        let dest = root.join(group);
        if fs::symlink_metadata(&dest).is_ok() {
            if !fs::symlink_metadata(&dest)?.is_symlink() {
                return fail(format!(
                    "Refusing to replace icon directory {}",
                    dest.display()
                ));
            }
            fs::remove_file(&dest)?
        }
        std::os::unix::fs::symlink(source, dest)?;
        contents.push_str(&format!(
            "\n[{group}]\nContext={context}\nType=Scalable\nSize=64\nMinSize=1\nMaxSize=512\n"
        ));
    }
    save(root.join("index.theme"), contents)?;
    if target.is_none() {
        run(
            "gsettings",
            &[
                "set",
                "org.gnome.desktop.interface",
                "icon-theme",
                "WhiteSur-dark-color",
            ],
        )?;
        run(
            "xfconf-query",
            &[
                "-c",
                "xsettings",
                "-p",
                "/Net/IconThemeName",
                "-n",
                "-t",
                "string",
                "-s",
                "WhiteSur-dark-color",
            ],
        )?
    }
    Ok(())
}
fn replace_with_backup(path: &Path, data: &[u8]) -> Result<()> {
    if let Ok(original) = fs::read(path) {
        if original == data {
            return Ok(());
        }
        let mut backup = tempfile::Builder::new()
            .prefix(&format!(
                "{}.bak.",
                path.file_name().unwrap_or_default().to_string_lossy()
            ))
            .tempfile_in(path.parent().ok_or("Invalid system path")?)?;
        use std::io::Write;
        backup.write_all(&original)?;
        backup.as_file_mut().sync_all()?;
        let (_, name) = backup.keep()?;
        println!("Backup: {}", name.display())
    }
    save(path, data)
}
const MIRRORS_HELP: &str = "Usage: arch mirrors [action]

mirrors
├── --update               Refresh Pacman mirrors with Reflector (default, requires root)
└── --install              Seed mirror list if unconfigured and set ParallelDownloads (requires root)

Examples:
  sudo arch mirrors --update
  sudo arch mirrors --install

Requires root (sudo). Refreshes HTTPS mirrors in Japan, Taiwan, Singapore, KR via Reflector.";

pub fn mirrors(args: &[String]) -> Result<()> {
    if args
        .iter()
        .any(|arg| matches!(arg.as_str(), "--help" | "-h"))
    {
        println!("{MIRRORS_HELP}");
        return Ok(());
    }
    let mut action = None;
    for arg in args {
        match arg.as_str() {
            "--update" | "--install" => {
                if action.replace(arg.as_str()).is_some() {
                    return fail("Choose one mirrors action; use arch mirrors --help");
                }
            }
            _ => {
                return fail(format!(
                    "Unknown mirrors option: {arg}; use arch mirrors --help"
                ));
            }
        }
    }
    let action = action.unwrap_or("--update");
    if output("id", &["-u"])?.trim() != "0" {
        return fail("Run arch mirrors with sudo");
    }
    let dir = Path::new("/etc/pacman.d");
    let _lock = fs::File::open(dir)?;
    _lock.lock()?;
    let dest = dir
        .join("mirrorlist")
        .canonicalize()
        .unwrap_or(dir.join("mirrorlist"));
    let original = text(&dest);
    let configured = original.lines().any(|l| {
        matches!(
            l.trim().split('=').next().map(str::trim),
            Some("Server" | "Include")
        )
    });
    if action == "--update" || !configured {
        let data = if action == "--update" {
            output(
                "reflector",
                &[
                    "--country",
                    "Japan,Taiwan,Singapore,KR",
                    "--protocol",
                    "https",
                    "--latest",
                    "20",
                    "--sort",
                    "rate",
                ],
            )?
        } else {
            fs::read_to_string(repo().join(".config/pacman/mirrorlist"))?
        };
        validate_mirrors(&data)?;
        replace_with_backup(&dest, data.as_bytes())?
    }
    if action == "--install" {
        let conf = Path::new("/etc/pacman.conf").canonicalize()?;
        let original = fs::read_to_string(&conf)?;
        let updated = parallel_downloads(&original)?;
        replace_with_backup(&conf, updated.as_bytes())?
    }
    Ok(())
}
pub fn validate_mirrors(data: &str) -> Result<()> {
    let mut count = std::collections::HashSet::new();
    for line in data.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let url = line
            .strip_prefix("Server")
            .and_then(|s| s.trim_start().strip_prefix('='))
            .map(str::trim)
            .ok_or("Invalid mirror list entry")?;
        if !url.starts_with("https://")
            || !url.ends_with("/$repo/os/$arch") && !url.ends_with("/$repo/os/$arch/")
            || url.contains(char::is_whitespace)
        {
            return fail("Invalid HTTPS mirror server");
        };
        count.insert(url);
    }
    if count.len() < 3 {
        return fail("At least three distinct mirror servers are required");
    };
    Ok(())
}
pub fn parallel_downloads(original: &str) -> Result<String> {
    let mut options = false;
    let mut found = false;
    let mut lines = vec![];
    for line in original.lines() {
        if line.trim_start().starts_with('[') {
            if options {
                lines.push("ParallelDownloads = 10".into())
            }
            options = line.trim().split('#').next().map(str::trim) == Some("[options]");
            found |= options;
        }
        if options && line.trim_start().starts_with("ParallelDownloads") {
            continue;
        }
        lines.push(line.to_owned())
    }
    if options {
        lines.push("ParallelDownloads = 10".into())
    }
    if !found {
        return fail("pacman.conf has no [options] section");
    };
    Ok(lines.join("\n") + "\n")
}

pub fn media_build(args: &[String]) -> Result<()> {
    let source = match args {
        [] => std::env::var_os("ARCH_SWAYNC_SOURCE").map(PathBuf::from),
        [flag, path] if flag == "--source" => Some(PathBuf::from(path)),
        _ => return fail("Usage: arch build-media-progress --source LOCAL_CHECKOUT"),
    };
    let source=source.ok_or("A local SwayNC v0.12.7 checkout is required; set ARCH_SWAYNC_SOURCE or pass --source. Arch will not fetch a remote repository for this build.")?.canonicalize()?;
    let revision = output(
        "git",
        &["-C", &source.to_string_lossy(), "rev-parse", "HEAD"],
    )?;
    if revision.trim() != "25044b7ba9880df4e443385516a7aabe8868e953" {
        return fail("SwayNC source must be the pinned v0.12.7 revision");
    }
    let workspace = tempfile::Builder::new().prefix("arch-swaync-").tempdir()?;
    let checkout = workspace.path().join("source");
    fs::create_dir_all(&checkout)?;
    for file in crate::common::walk(&source)? {
        let relative = file.strip_prefix(&source)?;
        if relative
            .components()
            .any(|c| matches!(c.as_os_str().to_str(), Some(".git" | "build")))
        {
            continue;
        }
        let target = checkout.join(relative);
        fs::create_dir_all(target.parent().unwrap())?;
        if file.is_file() {
            crate::common::copy(&file, &target)?
        }
    }
    let patch = repo().join(".config/swaync/patches/media-progress.patch");
    let status = Command::new("git")
        .arg("apply")
        .arg(patch)
        .arg(repo().join(".config/swaync/patches/notification-card.patch"))
        .current_dir(&checkout)
        .status()?;
    if !status.success() {
        return fail("Could not apply the SwayNC patches");
    }
    let build = workspace.path().join("build");
    let prefix = format!("--prefix={}", home()?.join(".local").display());
    run(
        "meson",
        &[
            "setup",
            &build.to_string_lossy(),
            &checkout.to_string_lossy(),
            &prefix,
            "--sysconfdir=/etc",
            "--buildtype=release",
            "-Dman-pages=false",
            "-Dsystemd-service=false",
        ],
    )?;
    run("meson", &["compile", "-C", &build.to_string_lossy()])?;
    run(
        "meson",
        &["test", "-C", &build.to_string_lossy(), "--print-errorlogs"],
    )?;
    let dest = home()?.join(".local/bin/swaync-media");
    fs::create_dir_all(dest.parent().unwrap())?;
    let staged = tempfile::NamedTempFile::new_in(dest.parent().unwrap())?;
    crate::common::copy(&build.join("src/swaync"), staged.path())?;
    staged.persist(dest)?;
    save(
        config()?.join("systemd/user/swaync.service.d/media-progress.conf"),
        "[Service]\nExecStart=\nExecStart=%h/.local/bin/swaync-media\n",
    )?;
    run("systemctl", &["--user", "daemon-reload"])?;
    run("systemctl", &["--user", "restart", "swaync.service"])?;
    Ok(())
}
/// systemd's notification service entry point: prefer the optional patched
/// build, otherwise use the distro binary. exec keeps service ownership intact.
pub fn swaync_service(args: &[String]) -> Result<()> {
    if matches!(args, [flag] if matches!(flag.as_str(), "--help" | "-h")) {
        println!(
            "Usage: arch swaync-service\nStart patched SwayNC when installed, otherwise the distro SwayNC."
        );
        return Ok(());
    }
    if !args.is_empty() {
        return fail("Usage: arch swaync-service");
    }
    use std::os::unix::process::CommandExt;
    let patched = home()?.join(".local/bin/swaync-media");
    let program = if patched.is_file() {
        patched.into_os_string()
    } else {
        "swaync".into()
    };
    Err(Command::new(program).exec().into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pacman_options_do_not_modify_other_sections() {
        let text =
            parallel_downloads("[options]\n#ParallelDownloads = 5\nColor\n[core]\nServer = test\n")
                .unwrap();
        assert!(text.contains("ParallelDownloads = 10\n[core]"));
        assert!(text.contains("Server = test"));
        assert!(parallel_downloads("[core]\n").is_err());
    }
    #[test]
    fn mirrors_need_distinct_https_servers() {
        assert!(validate_mirrors("Server = https://a/$repo/os/$arch\nServer = https://b/$repo/os/$arch\nServer = https://c/$repo/os/$arch\n").is_ok());
        assert!(validate_mirrors("Server = http://a/$repo/os/$arch").is_err());
    }
}
