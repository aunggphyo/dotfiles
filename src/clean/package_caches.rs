use super::dependency_dirs::{CONFINED, require_owner};
use crate::common::{Result, fail, home};
use rustix::{
    fd::OwnedFd,
    fs::{FileType, FlockOperation, Mode, OFlags, flock, fstat, openat2},
};
use std::{env, fs::File, io::Read, os::unix::fs::PermissionsExt, path::PathBuf, process::Command};

pub(super) fn executable(name: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?)
        .filter_map(|dir| std::path::absolute(dir.join(name)).ok())
        .find(|path| {
            path.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

pub(super) fn query(command: &mut Command) -> Result<String> {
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

pub(super) fn go_build_marker(dir: &OwnedFd) -> bool {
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

pub(super) fn cargo_home() -> Result<PathBuf> {
    match env::var_os("CARGO_HOME").filter(|value| !value.is_empty()) {
        Some(path) => Ok(std::path::absolute(PathBuf::from(path))?),
        None => Ok(home()?.join(".cargo")),
    }
}

pub(super) fn cargo_locks(fd: &OwnedFd) -> Result<(OwnedFd, OwnedFd)> {
    // Follow Cargo's lock order and keep both locks held until removal finishes.
    let lock = |name: &str| -> Result<_> {
        let lock_fd = openat2(
            fd,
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
    Ok((lock(".package-cache-mutate")?, lock(".package-cache")?))
}
