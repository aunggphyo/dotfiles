//! Directory watches survive atomic replacement of the files they contain.
use crate::common::Result;
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags},
};
use std::{
    collections::HashMap,
    fs,
    mem::MaybeUninit,
    os::{fd::OwnedFd, unix::ffi::OsStrExt},
    path::{Path, PathBuf},
    time::Duration,
};

pub struct DirectoryWatch {
    fd: OwnedFd,
    directories: HashMap<i32, PathBuf>,
}

impl DirectoryWatch {
    pub fn new() -> Result<Self> {
        Ok(Self {
            fd: inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC)?,
            directories: HashMap::new(),
        })
    }
    pub fn add(&mut self, path: &Path, recursive: bool) -> Result<()> {
        let flags = WatchFlags::CLOSE_WRITE
            | WatchFlags::CREATE
            | WatchFlags::DELETE
            | WatchFlags::MOVE
            | WatchFlags::DELETE_SELF
            | WatchFlags::MOVE_SELF;
        let wd = inotify::add_watch(&self.fd, path, flags)?;
        self.directories.insert(wd, path.to_owned());
        if recursive {
            for entry in fs::read_dir(path)? {
                let entry = entry?;
                if entry.file_type()?.is_dir() {
                    self.add(&entry.path(), true)?;
                }
            }
        }
        Ok(())
    }
    pub fn wait(&self, timeout: Option<Duration>) -> Result<bool> {
        let limit = timeout.map(Timespec::try_from).transpose()?;
        let mut fds = [PollFd::new(&self.fd, PollFlags::IN)];
        Ok(poll(&mut fds, limit.as_ref())? > 0)
    }
    pub fn drain(&self, mut changed: impl FnMut(&Path, ReadFlags)) -> Result<()> {
        let mut buf = [MaybeUninit::uninit(); 8192];
        let mut reader = inotify::Reader::new(&self.fd, &mut buf);
        loop {
            let event = match reader.next() {
                Ok(event) => event,
                Err(rustix::io::Errno::AGAIN) => return Ok(()),
                Err(error) => return Err(error.into()),
            };
            if event.events().contains(ReadFlags::QUEUE_OVERFLOW) {
                changed(Path::new(""), event.events());
            } else if let Some(dir) = self.directories.get(&event.wd()) {
                let path = match event.file_name() {
                    Some(name) => dir.join(std::ffi::OsStr::from_bytes(name.to_bytes())),
                    None => dir.clone(),
                };
                changed(&path, event.events());
            }
        }
    }
}
