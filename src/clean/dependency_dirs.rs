use crate::common::{Result, fail, home};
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
    collections::BTreeSet,
    ffi::OsStr,
    os::unix::ffi::OsStrExt,
    path::{Component, Path, PathBuf},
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

fn open_dir(parent: BorrowedFd<'_>, path: &Path) -> rustix::io::Result<OwnedFd> {
    openat2(parent, path, DIRECTORY, Mode::empty(), CONFINED)
}

fn same_entry(first: &Stat, second: &Stat) -> bool {
    first.st_dev == second.st_dev && first.st_ino == second.st_ino
}

pub(super) fn remove_tree(
    parent: BorrowedFd<'_>,
    path: &Path,
    expected: Option<&Stat>,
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
            remove_tree(
                dir.as_fd(),
                Path::new(OsStr::from_bytes(name.to_bytes())),
                Some(&stat),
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

pub(super) struct NodeModules {
    roots: Vec<ScanRoot>,
    errors: bool,
}

struct ScanRoot {
    path: PathBuf,
    fd: OwnedFd,
    targets: Vec<(PathBuf, Stat)>,
}

impl NodeModules {
    pub(super) fn preview(mut paths: Vec<PathBuf>) -> Result<Self> {
        if paths.is_empty() {
            paths.push(home()?);
        }
        paths.sort();
        paths.dedup();
        let mut roots = Vec::new();
        let mut seen = BTreeSet::new();
        let mut errors = false;
        for path in paths {
            let fd = match owned_directory(&path) {
                Ok(fd) => fd,
                Err(err) => {
                    eprintln!("Cannot scan {path:?}: {err}");
                    errors = true;
                    continue;
                }
            };
            println!("Scanning for node_modules under {path:?}");
            let mut root = ScanRoot {
                path,
                fd,
                targets: Vec::new(),
            };
            scan(
                root.fd.as_fd(),
                Path::new(""),
                &mut root.targets,
                &mut |path, error| {
                    eprintln!("Cannot scan {:?}: {error}", root.path.join(path));
                    errors = true;
                },
            );
            root.targets.sort_by(|a, b| a.0.cmp(&b.0));
            root.targets.retain(|(path, stat)| {
                if seen.insert((stat.st_dev, stat.st_ino)) {
                    println!("Would remove {:?}", root.path.join(path));
                    true
                } else {
                    false
                }
            });
            roots.push(root);
        }
        let count: usize = roots.iter().map(|root| root.targets.len()).sum();
        println!(
            "{count} node_modules directories found. Projects may need a dependency reinstall."
        );
        Ok(Self { roots, errors })
    }

    pub(super) fn had_errors(&self) -> bool {
        self.errors
    }

    pub(super) fn execute(self) -> bool {
        let mut errors = self.errors;
        let mut count = 0;
        for root in self.roots {
            for (path, stat) in root.targets {
                match remove_tree(root.fd.as_fd(), &path, Some(&stat)) {
                    Ok(true) => {
                        println!("Removed {:?}", root.path.join(path));
                        count += 1;
                    }
                    Ok(false) => println!("Already absent: {:?}", root.path.join(path)),
                    Err(error) => {
                        eprintln!("Could not fully remove {:?}: {error}", root.path.join(path));
                        errors = true;
                    }
                }
            }
        }
        println!("Removed {count} node_modules directories");
        errors
    }
}

fn scan(
    dir: BorrowedFd<'_>,
    relative: &Path,
    targets: &mut Vec<(PathBuf, Stat)>,
    report: &mut impl FnMut(&Path, Errno),
) {
    let entries = match Dir::read_from(dir) {
        Ok(entries) => entries,
        Err(error) => return report(relative, error),
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                report(relative, error);
                break;
            }
        };
        let name = entry.file_name().to_bytes();
        if name.starts_with(b".")
            || !matches!(entry.file_type(), FileType::Directory | FileType::Unknown)
        {
            continue;
        }
        let name = Path::new(OsStr::from_bytes(name));
        let path = relative.join(name);
        let child = match open_dir(dir, name) {
            Ok(child) => child,
            Err(Errno::NOENT | Errno::NOTDIR | Errno::LOOP | Errno::XDEV) => continue,
            Err(error) => {
                report(&path, error);
                continue;
            }
        };
        let stat = match fstat(&child) {
            Ok(stat) => stat,
            Err(error) => {
                report(&path, error);
                continue;
            }
        };
        if stat.st_uid != geteuid().as_raw() {
            continue;
        }
        if name == Path::new("node_modules") {
            targets.push((path, stat));
        } else {
            scan(child.as_fd(), &path, targets, report);
        }
    }
}
