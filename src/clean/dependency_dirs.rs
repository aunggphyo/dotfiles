use crate::common::{Result, fail};
use rustix::{
    fd::{AsFd, BorrowedFd, OwnedFd},
    fs::{
        AtFlags, CWD, Dir, FileType, Mode, OFlags, ResolveFlags, Stat, fstat, openat2, statat,
        unlinkat,
    },
    io::Errno,
    process::geteuid,
};
use std::{
    ffi::OsStr,
    os::unix::ffi::OsStrExt,
    path::{Component, Path},
};

const DIRECTORY: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::CLOEXEC);
pub(super) const CONFINED: ResolveFlags = ResolveFlags::BENEATH
    .union(ResolveFlags::NO_XDEV)
    .union(ResolveFlags::NO_SYMLINKS);

pub(super) fn owned_directory(path: &Path) -> Result<OwnedFd> {
    if !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
        return fail(format!(
            "Expected an absolute directory without '..': {path:?}"
        ));
    }
    let fd = openat2(
        CWD,
        path,
        DIRECTORY,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )?;
    require_owner(&fstat(&fd)?)?;
    Ok(fd)
}

pub(super) fn require_owner(stat: &Stat) -> Result<()> {
    if stat.st_uid != geteuid().as_raw() {
        return fail("Directory or entry belongs to another user");
    }
    Ok(())
}

pub(super) fn open_dir(parent: BorrowedFd<'_>, path: &Path) -> rustix::io::Result<OwnedFd> {
    openat2(parent, path, DIRECTORY, Mode::empty(), CONFINED)
}

pub(super) fn same_entry(first: &Stat, second: &Stat) -> bool {
    first.st_dev == second.st_dev && first.st_ino == second.st_ino
}

pub(super) fn remove_tree_checked(
    parent: BorrowedFd<'_>,
    path: &Path,
    expected: Option<&Stat>,
    cancelled: &impl Fn() -> bool,
) -> Result<bool> {
    let parent_path = path.parent().filter(|p| !p.as_os_str().is_empty());
    let parent_fd = match parent_path.map(|p| open_dir(parent, p)).transpose() {
        Ok(fd) => fd,
        Err(Errno::NOENT) => return Ok(false),
        Err(err) => return Err(err.into()),
    };
    let parent = parent_fd.as_ref().map_or(parent, |fd| fd.as_fd());
    let name = Path::new(path.file_name().ok_or("Missing directory name")?);
    let dir = match open_dir(parent, name) {
        Ok(dir) => dir,
        Err(Errno::NOENT) => return Ok(false),
        Err(err) => return Err(err.into()),
    };
    let original = fstat(&dir)?;
    require_owner(&original)?;
    if expected.is_some_and(|stat| !same_entry(stat, &original)) {
        return fail("Directory changed since preview");
    }
    for entry in Dir::read_from(&dir)? {
        if cancelled() {
            return fail("Cleanup cancelled");
        }
        let entry = entry?;
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        let stat = match statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) => stat,
            Err(Errno::NOENT) => continue,
            Err(err) => return Err(err.into()),
        };
        require_owner(&stat)?;
        if FileType::from_raw_mode(stat.st_mode) == FileType::Directory {
            remove_tree_checked(
                dir.as_fd(),
                Path::new(OsStr::from_bytes(name.to_bytes())),
                Some(&stat),
                cancelled,
            )?;
        } else if let Err(err) = unlinkat(&dir, name, AtFlags::empty())
            && err != Errno::NOENT
        {
            return Err(err.into());
        }
    }
    if !same_entry(&original, &statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)?) {
        return fail("Directory changed during cleanup");
    }
    unlinkat(parent, name, AtFlags::REMOVEDIR)?;
    Ok(true)
}
