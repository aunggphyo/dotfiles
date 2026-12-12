use super::dependency_dirs::{CONFINED, owned_directory, remove_tree, require_owner};
use crate::common::{Result, fail, home};
use rustix::{
    fd::OwnedFd,
    fs::{FileType, FlockOperation, Mode, OFlags, flock, fstat, openat2},
    io::Errno,
};
use std::{
    env,
    fs::File,
    io::Read,
    os::{fd::AsFd, unix::fs::PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
};

const CARGO_DIRS: [&str; 5] = [
    "registry/cache",
    "registry/src",
    "registry/index",
    "git/db",
    "git/checkouts",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Cache {
    Go,
    Cargo,
    Bun,
    Npm,
    Pnpm,
    Yarn,
}

pub(super) const ALL: [Cache; 6] = [
    Cache::Go,
    Cache::Cargo,
    Cache::Bun,
    Cache::Npm,
    Cache::Pnpm,
    Cache::Yarn,
];

impl Cache {
    pub(super) fn from_flag(flag: &str) -> Option<Self> {
        Some(match flag {
            "--go-cache" => Self::Go,
            "--cargo-cache" | "--rust-cache" => Self::Cargo,
            "--bun-cache" => Self::Bun,
            "--npm-cache" => Self::Npm,
            "--pnpm-cache" => Self::Pnpm,
            "--yarn-cache" => Self::Yarn,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::Go => "go",
            Self::Cargo => "cargo",
            Self::Bun => "bun",
            Self::Npm => "npm",
            Self::Pnpm => "pnpm",
            Self::Yarn => "yarn",
        }
    }

    pub(super) fn preview(self, explicit: bool) -> Result<Option<Action>> {
        if self == Self::Cargo {
            let path = cargo_home()?;
            require_dedicated_path(&path, "Cargo home")?;
            match owned_directory(&path) {
                Ok(_) => {}
                Err(err) if err.downcast_ref::<Errno>() == Some(&Errno::NOENT) => {
                    println!("Cargo cache absent at {path:?}");
                    return Ok(None);
                }
                Err(err) => return Err(format!("Cannot open Cargo home {path:?}: {err}").into()),
            }
            println!(
                "Would remove Cargo's downloaded registries and Git dependencies under {path:?}"
            );
            return Ok(Some(Action { cache: self, path }));
        }
        let Some(path) = executable(self.name()) else {
            println!(
                "Skipping {} cache: executable unavailable on PATH",
                self.name()
            );
            if explicit {
                return fail(format!("{} is unavailable on PATH", self.name()));
            }
            return Ok(None);
        };
        let description = match self {
            Self::Go => "go clean -cache -testcache -fuzzcache -modcache",
            Self::Bun => "bun pm cache rm",
            Self::Npm => "npm cache clean --force (package cache)",
            Self::Pnpm => "pnpm store prune (unreferenced packages)",
            Self::Yarn => "yarn cache clean (Classic) or yarn cache clean --mirror (modern Yarn)",
            Self::Cargo => unreachable!(),
        };
        println!("Would run {description}");
        Ok(Some(Action { cache: self, path }))
    }
}

pub(super) struct Action {
    cache: Cache,
    path: PathBuf,
}

impl Action {
    pub(super) fn execute(self) -> bool {
        let result = match self.cache {
            Cache::Cargo => clean_cargo(&self.path),
            Cache::Go => self.clean_go(),
            Cache::Bun => self.clean_bun(),
            Cache::Npm => run(&mut self.command().args(["cache", "clean", "--force"])),
            Cache::Pnpm => run(&mut self.command().args(["store", "prune"])),
            Cache::Yarn => self.clean_yarn(),
        };
        match result {
            Ok(()) => {
                println!("{} cache cleanup finished", self.cache.name());
                false
            }
            Err(error) => {
                eprintln!("{} cache cleanup failed: {error}", self.cache.name());
                true
            }
        }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.path);
        // Use user-level tool configuration and avoid project-local Yarn caches.
        command.current_dir("/").env("COREPACK_ENABLE_NETWORK", "0");
        command
    }

    fn clean_go(&self) -> Result<()> {
        let mut cmd = self.command();
        cmd.env("GOTOOLCHAIN", "local");
        let vars: serde_json::Value =
            serde_json::from_str(&query(cmd.args(["env", "-json", "GOCACHE", "GOMODCACHE"]))?)?;
        let build = vars["GOCACHE"]
            .as_str()
            .ok_or("Go did not report GOCACHE")?;
        let modules = vars["GOMODCACHE"]
            .as_str()
            .ok_or("Go did not report GOMODCACHE")?;
        validate_cache(
            Path::new(modules),
            "pkg/mod",
            |fd| {
                openat2(
                    fd,
                    "cache/download",
                    OFlags::DIRECTORY | OFlags::PATH,
                    Mode::empty(),
                    CONFINED,
                )
                .is_ok()
            },
            "Go module",
        )?;
        let mut cmd = self.command();
        cmd.env("GOTOOLCHAIN", "local")
            .env("GOMODCACHE", modules)
            .env("GOCACHE", build)
            .args(["clean", "-modcache"]);
        if build != "off" {
            validate_cache(Path::new(build), "go-build", go_build_marker, "Go build")?;
            cmd.args(["-cache", "-testcache", "-fuzzcache"]);
        }
        run(&mut cmd)
    }

    fn clean_bun(&self) -> Result<()> {
        let cache = query(self.command().args(["pm", "cache"]))?;
        validate_cache(Path::new(&cache), "install/cache", |_| false, "Bun")?;
        run(self
            .command()
            .env("BUN_INSTALL_CACHE_DIR", cache)
            .args(["pm", "cache", "rm"]))
    }

    fn clean_yarn(&self) -> Result<()> {
        let version = query(self.command().arg("--version"))?;
        let major = version
            .split('.')
            .next()
            .and_then(|major| major.parse::<u32>().ok());
        let mut cmd = self.command();
        cmd.args(["cache", "clean"]);
        match major {
            Some(1) => run(&mut cmd),
            Some(2..) => {
                // With global cache mode enabled, Yarn treats the global directory as
                // the primary cache and --mirror skips it. Use an empty temporary
                // primary cache so Yarn always targets only the global mirror.
                let scratch = tempfile::tempdir()?;
                run(cmd
                    .arg("--mirror")
                    .env("YARN_ENABLE_GLOBAL_CACHE", "false")
                    .env("YARN_ENABLE_MIRROR", "true")
                    .env("YARN_CACHE_FOLDER", scratch.path()))
            }
            _ => fail("Could not determine Yarn version"),
        }
    }
}

fn executable(name: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?)
        .filter_map(|dir| std::path::absolute(dir.join(name)).ok())
        .find(|path| {
            path.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

fn query(command: &mut Command) -> Result<String> {
    let output = command.output()?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        return fail(format!(
            "Tool query failed ({}): {}",
            output.status,
            detail.trim()
        ));
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn run(command: &mut Command) -> Result<()> {
    let status = command.status()?;
    if !status.success() {
        return fail(format!("Tool exited with {status}"));
    }
    Ok(())
}

fn validate_cache(
    path: &Path,
    expected_suffix: &str,
    verified: impl FnOnce(&OwnedFd) -> bool,
    label: &str,
) -> Result<()> {
    require_dedicated_path(path, label)?;
    match owned_directory(path) {
        Ok(fd) => {
            if path.ends_with(expected_suffix) || verified(&fd) {
                return Ok(());
            }
        }
        Err(err)
            if err.downcast_ref::<Errno>() == Some(&Errno::NOENT)
                && path.ends_with(expected_suffix) =>
        {
            return Ok(());
        }
        Err(err) => return fail(format!("Cannot validate {label} cache {path:?}: {err}")),
    }
    fail(format!(
        "Refusing unrecognized {label} cache location {path:?}"
    ))
}

fn go_build_marker(dir: &OwnedFd) -> bool {
    let Ok(file) = openat2(
        dir,
        "README",
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
        CONFINED,
    ) else {
        return false;
    };
    if !fstat(&file)
        .is_ok_and(|stat| FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile)
    {
        return false;
    }
    const MARKER: &[u8] = b"This directory holds cached build artifacts from the Go build system.";
    let mut prefix = [0; MARKER.len()];
    File::from(file).read_exact(&mut prefix).is_ok() && prefix == MARKER
}

fn require_dedicated_path(path: &Path, label: &str) -> Result<()> {
    if home()?.starts_with(path) {
        return fail(format!("Refusing to clean {label} at {path:?}"));
    }
    Ok(())
}

fn cargo_home() -> Result<PathBuf> {
    match env::var_os("CARGO_HOME").filter(|value| !value.is_empty()) {
        Some(path) => Ok(std::path::absolute(PathBuf::from(path))?),
        None => Ok(home()?.join(".cargo")),
    }
}

fn clean_cargo(path: &Path) -> Result<()> {
    let fd = owned_directory(path)?;
    // Follow Cargo's lock order and keep both locks held until removal finishes.
    let lock = |name: &str| -> Result<_> {
        let lock_fd = openat2(
            &fd,
            name,
            OFlags::RDWR | OFlags::CREATE | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::RUSR | Mode::WUSR,
            CONFINED,
        )?;
        let stat = fstat(&lock_fd)?;
        require_owner(&stat)?;
        if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
            return fail("Invalid Cargo cache lock file");
        }
        flock(&lock_fd, FlockOperation::NonBlockingLockExclusive).map_err(|err| {
            format!("Cannot lock Cargo's cache, close running Cargo jobs and retry: {err}")
        })?;
        Ok(lock_fd)
    };
    let _mutate = lock(".package-cache-mutate")?;
    let _download = lock(".package-cache")?;
    let mut failures = 0;
    for dir in CARGO_DIRS {
        match remove_tree(fd.as_fd(), Path::new(dir), None) {
            Ok(true) => println!("Removed {:?}", path.join(dir)),
            Ok(false) => {}
            Err(error) => {
                eprintln!("Could not fully remove {:?}: {error}", path.join(dir));
                failures += 1;
            }
        }
    }
    if failures > 0 {
        return fail("Some Cargo cache directories could not be removed");
    }
    Ok(())
}
