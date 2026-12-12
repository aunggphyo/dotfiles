//! Open only explicit targets and resolve every path component without symlinks.
use crate::common::{Result, fail};
use rustix::fs::{Mode, OFlags, ResolveFlags, open, openat2};
use std::{
    ffi::OsStr,
    fs::{File, Metadata},
    io::{Read, Seek, SeekFrom},
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Component, Path, PathBuf},
};

fn resolve(path: &Path, flags: OFlags) -> Result<Option<File>> {
    let relative = path
        .strip_prefix("/")
        .map_err(|_| "Cleanup paths must be absolute")?;
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return fail("Unsafe cleanup path");
    }
    let root = open(
        "/",
        OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    match openat2(
        root,
        relative,
        flags | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS,
    ) {
        Ok(fd) => Ok(Some(fd.into())),
        Err(rustix::io::Errno::NOENT) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn directory(path: &Path) -> Result<Option<File>> {
    resolve(path, OFlags::RDONLY | OFlags::DIRECTORY)
}

pub(super) fn regular(path: &Path, write: bool) -> Result<Option<File>> {
    let Some(path_fd) = resolve(path, OFlags::PATH)? else {
        return Ok(None);
    };
    verify(&path_fd.metadata()?)?;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(write)
        .open(fd_path(&path_fd))?;
    verify(&file.metadata()?)?;
    Ok(Some(file))
}

pub(super) fn verify(metadata: &Metadata) -> Result<()> {
    if !metadata.is_file()
        || metadata.uid() != rustix::process::getuid().as_raw()
        || metadata.nlink() != 1
    {
        return fail("Cleanup target must be a user-owned regular file with one link");
    }
    Ok(())
}

pub(super) fn fd_path(file: &File) -> PathBuf {
    PathBuf::from(format!(
        "/proc/{}/fd/{}",
        std::process::id(),
        file.as_raw_fd()
    ))
}

pub(super) fn read_text(path: &Path, limit: u64) -> Result<Option<String>> {
    regular(path, false)?
        .map(|mut f| text(&mut f, limit))
        .transpose()
}

pub(super) fn text(file: &mut File, limit: u64) -> Result<String> {
    file.seek(SeekFrom::Start(0))?;
    let mut content = String::new();
    file.take(limit + 1)
        .read_to_string(&mut content)
        .map_err(|_| "Could not read the verified text store")?;
    if content.len() as u64 > limit {
        return fail("Text store exceeds cleanup's verification limit");
    }
    Ok(content)
}

pub(super) fn allocated(metadata: &Metadata) -> u64 {
    metadata.blocks().saturating_mul(512)
}

pub(super) fn remove(dir: &File, name: &OsStr, file: &File) -> Result<u64> {
    use rustix::fs::{AtFlags, statat, unlinkat};
    let info = file.metadata()?;
    verify(&info)?;
    let current = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
    if current.st_dev as u64 != info.dev() || current.st_ino as u64 != info.ino() {
        return fail("Cache entry changed during cleanup");
    }
    unlinkat(dir, name, AtFlags::empty())?;
    Ok(allocated(&info))
}

pub(super) fn regular_at(dir: &File, name: &OsStr) -> Result<File> {
    let fd = openat2(
        dir,
        name,
        OFlags::PATH | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS,
    )?;
    let path_fd: File = fd.into();
    verify(&path_fd.metadata()?)?;
    Ok(File::open(fd_path(&path_fd))?)
}
