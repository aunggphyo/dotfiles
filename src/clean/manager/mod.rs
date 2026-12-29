//! Cleanup plans contain only recognized, confined cleanup targets.
mod packages;
mod projects;

use super::{Category, Options, Stats, Status, TargetResult, dependency_dirs as dirs, storage};
use crate::common::{Result, fail, home};
use crate::workflows::runtime::cache;
use rustix::{
    fd::{AsFd, BorrowedFd},
    fs::{AtFlags, Dir, FileType, Stat, fstat, statat, unlinkat},
    io::Errno,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::OsStr,
    fs,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Clone)]
pub(super) struct Target {
    root: PathBuf,
    relative: PathBuf,
    anchor: Stat,
    entry: Stat,
}

impl Target {
    fn new(root: &Path, path: &Path) -> Result<Option<Self>> {
        if !root.starts_with(home()?) || path == root || path.to_str().is_none() {
            return fail(format!("Unsafe cleanup location: {}", path.display()));
        }
        let relative = path.strip_prefix(root)?.to_owned();
        let parent = relative.parent().filter(|p| !p.as_os_str().is_empty());
        let attempt = || -> Result<Self> {
            let home = dirs::owned_directory(&home()?)?;
            let base = dirs::open_dir(home.as_fd(), &root.strip_prefix(super::home()?)?.join("."))?;
            let anchor = fstat(&base)?;
            dirs::require_owner(&anchor)?;
            let parent = parent
                .map(|p| dirs::open_dir(base.as_fd(), p))
                .transpose()?;
            let entry = statat(
                parent.as_ref().unwrap_or(&base),
                relative.file_name().ok_or("Invalid cleanup name")?,
                AtFlags::SYMLINK_NOFOLLOW,
            )?;
            dirs::require_owner(&entry)?;
            if !matches!(
                FileType::from_raw_mode(entry.st_mode),
                FileType::Directory | FileType::RegularFile
            ) {
                return fail("Cleanup target must be a regular file or directory");
            }
            Ok(Self {
                root: root.to_owned(),
                relative: relative.clone(),
                anchor,
                entry,
            })
        };
        match attempt() {
            Ok(target) => Ok(Some(target)),
            Err(err) if err.downcast_ref::<Errno>() == Some(&Errno::NOENT) => Ok(None),
            Err(err) => Err(err),
        }
    }

    fn path(&self) -> PathBuf {
        self.root.join(&self.relative)
    }

    fn base(&self) -> Result<rustix::fd::OwnedFd> {
        let home_path = home()?;
        let home = dirs::owned_directory(&home_path)?;
        let fd = dirs::open_dir(home.as_fd(), &self.root.strip_prefix(home_path)?.join("."))?;
        let current = fstat(&fd)?;
        dirs::require_owner(&current)?;
        if !dirs::same_entry(&current, &self.anchor) {
            return fail("Cleanup parent changed after preview");
        }
        Ok(fd)
    }

    fn inspect(&self, usage: &mut Usage, cancelled: &impl Fn() -> bool) -> Result<()> {
        let base = self.base()?;
        let stat = statat(&base, &self.relative, AtFlags::SYMLINK_NOFOLLOW)?;
        if !dirs::same_entry(&stat, &self.entry) {
            return fail("Cleanup target changed after preview");
        }
        usage.walk(base.as_fd(), &self.relative, stat, cancelled)
    }

    fn remove(&self, cancelled: &impl Fn() -> bool) -> Result<bool> {
        let base = self.base()?;
        if FileType::from_raw_mode(self.entry.st_mode) == FileType::Directory {
            return dirs::remove_tree_checked(
                base.as_fd(),
                &self.relative,
                Some(&self.entry),
                cancelled,
            );
        }
        let parent = self.relative.parent().filter(|p| !p.as_os_str().is_empty());
        let parent = parent
            .map(|p| dirs::open_dir(base.as_fd(), p))
            .transpose()?;
        let parent = parent.as_ref().unwrap_or(&base);
        let name = self.relative.file_name().ok_or("Missing cleanup name")?;
        match statat(parent, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) if dirs::same_entry(&stat, &self.entry) => {
                dirs::require_owner(&stat)?;
                unlinkat(parent, name, AtFlags::empty())?;
                Ok(true)
            }
            Ok(_) => fail("Cleanup target changed after preview"),
            Err(Errno::NOENT) => Ok(false),
            Err(err) => Err(err.into()),
        }
    }
}

#[derive(Default)]
struct Usage {
    bytes: u64,
    links: BTreeMap<(u64, u64), (u64, u64, u64)>,
}

impl Usage {
    fn walk(
        &mut self,
        parent: BorrowedFd<'_>,
        path: &Path,
        stat: Stat,
        cancelled: &impl Fn() -> bool,
    ) -> Result<()> {
        if cancelled() {
            return fail("Scan cancelled");
        }
        dirs::require_owner(&stat)?;
        let bytes = (stat.st_blocks as u64).saturating_mul(512);
        match FileType::from_raw_mode(stat.st_mode) {
            FileType::Directory => {
                let fd = dirs::open_dir(parent, path)?;
                if !dirs::same_entry(&stat, &fstat(&fd)?) {
                    return fail("Cache directory changed during scan");
                }
                for item in Dir::read_from(&fd)? {
                    let item = item?;
                    let name = item.file_name();
                    if matches!(name.to_bytes(), b"." | b"..") {
                        continue;
                    }
                    let entry = statat(&fd, name, AtFlags::SYMLINK_NOFOLLOW)?;
                    self.walk(
                        fd.as_fd(),
                        Path::new(OsStr::from_bytes(name.to_bytes())),
                        entry,
                        cancelled,
                    )?;
                }
                self.bytes += bytes;
            }
            FileType::RegularFile | FileType::Symlink => {
                if stat.st_nlink == 1 {
                    self.bytes += bytes;
                } else {
                    self.links
                        .entry((stat.st_dev as u64, stat.st_ino as u64))
                        .or_insert((bytes, stat.st_nlink as u64, 0))
                        .2 += 1;
                }
            }
            _ => return fail("Cache contains a special file"),
        }
        Ok(())
    }

    fn total(&self) -> u64 {
        self.bytes
            + self
                .links
                .values()
                .filter(|(_, links, seen)| links == seen)
                .map(|(b, _, _)| b)
                .sum::<u64>()
    }

    fn merge(&mut self, other: &Self) {
        self.bytes += other.bytes;
        for (&key, &(bytes, links, seen)) in &other.links {
            self.links.entry(key).or_insert((bytes, links, 0)).2 += seen;
        }
    }
}

#[derive(Default)]
pub(super) struct Measurements {
    entries: Vec<(Category, PathBuf, Usage)>,
}

impl Measurements {
    // Group hard-linked files with identical coverage once on the scan thread.
    // The menu can then merge a few groups instead of hundreds of thousands
    // of inodes for each selection. Cleanup plans and file identities are untouched.
    pub(super) fn compact(&mut self) {
        let mut files = HashMap::new();
        for (index, (_, _, usage)) in self.entries.iter_mut().enumerate() {
            for (inode, (bytes, links, seen)) in std::mem::take(&mut usage.links) {
                let (_, _, locations) = files
                    .entry(inode)
                    .or_insert_with(|| (bytes, links, Vec::new()));
                locations.push((index, seen));
            }
        }
        let mut groups = HashMap::new();
        for (inode, (bytes, links, locations)) in files {
            if locations.iter().map(|(_, seen)| seen).sum::<u64>() >= links {
                groups.entry((links, locations)).or_insert((inode, 0_u64)).1 += bytes;
            }
        }
        for ((links, locations), (representative, bytes)) in groups {
            for (index, seen) in locations {
                self.entries[index]
                    .2
                    .links
                    .insert(representative, (bytes, links, seen));
            }
        }
    }

    pub(super) fn estimate(&self, rows: &[&super::Row]) -> (u64, bool) {
        let categories: HashSet<_> = rows
            .iter()
            .filter(|row| row.status == super::Status::Ready)
            .map(|row| row.id)
            .collect();
        let measured: HashSet<_> = self.entries.iter().map(|(id, _, _)| *id).collect();
        let mut paths: Vec<_> = self
            .entries
            .iter()
            .filter(|(id, _, _)| categories.contains(id))
            .collect();
        paths.sort_by(|a, b| a.1.cmp(&b.1));
        // With paths in component order, descendants immediately follow their root.
        let mut covered: Option<&Path> = None;
        let mut usage = Usage::default();
        for (_, path, entry) in paths {
            if !covered.is_some_and(|root| path.starts_with(root)) {
                usage.merge(entry);
                covered = Some(path);
            }
        }
        let known = rows
            .iter()
            .filter(|row| !measured.contains(&row.id) || row.status == super::Status::Done)
            .filter_map(|row| row.bytes)
            .sum::<u64>();
        let unknown = rows.iter().any(|row| {
            row.bytes.is_none()
                && !matches!(
                    row.status,
                    super::Status::Unavailable | super::Status::Empty
                )
        });
        (known + usage.total(), unknown)
    }
}

pub(super) struct Plan {
    targets: Vec<Target>,
    paths: Vec<PathBuf>,
    read_only: Vec<PathBuf>,
    native: Option<packages::Native>,
    size_unknown: bool,
    note: String,
    errors: Vec<String>,
}

impl Plan {
    fn new(note: impl Into<String>) -> Self {
        Self {
            targets: Vec::new(),
            paths: Vec::new(),
            read_only: Vec::new(),
            native: None,
            size_unknown: false,
            note: note.into(),
            errors: Vec::new(),
        }
    }

    fn add(&mut self, root: &Path, path: &Path) {
        match Target::new(root, path) {
            Ok(Some(target)) => self.targets.push(target),
            Ok(None) => {}
            Err(error) => self.errors.push(format!("{}: {error}", path.display())),
        }
    }

    fn collapse(&mut self) {
        self.targets.sort_by_key(Target::path);
        let mut kept = Vec::<PathBuf>::new();
        self.targets.retain(|target| {
            let path = target.path();
            if kept.iter().any(|ancestor| path.starts_with(ancestor)) {
                return false;
            }
            kept.push(path);
            true
        });
    }

    pub(super) fn paths(&self) -> Vec<PathBuf> {
        self.targets
            .iter()
            .map(Target::path)
            .chain(self.paths.iter().cloned())
            .chain(self.read_only.iter().cloned())
            .collect()
    }

    pub(super) fn read_only(&self) -> bool {
        !self.read_only.is_empty() && self.targets.is_empty()
    }

    pub(super) fn exclude_covered(&mut self, covered: &[PathBuf]) {
        if self.native.is_none() {
            self.targets
                .retain(|target| !covered.iter().any(|path| target.path().starts_with(path)));
        }
    }

    pub(super) fn validate_scope(&self, covered: &[PathBuf]) -> Result<()> {
        if self.paths().iter().any(|target| {
            covered
                .iter()
                .any(|path| path.starts_with(target) || target.starts_with(path))
        }) {
            return fail("Cleanup overlaps a target already processed");
        }
        Ok(())
    }

    pub(super) fn same_remaining_scope(&self, previous: &Self, covered: &[PathBuf]) -> bool {
        let paths = previous.paths().into_iter().filter(|path| {
            self.native.is_some() || !covered.iter().any(|ancestor| path.starts_with(ancestor))
        });
        self.paths().into_iter().eq(paths)
            && self.targets.iter().all(|a| {
                previous.targets.iter().any(|b| {
                    a.relative == b.relative
                        && a.root == b.root
                        && dirs::same_entry(&a.entry, &b.entry)
                })
            })
            && self.native == previous.native
    }

    pub(super) fn preview(
        &self,
        measurements: &mut Measurements,
        category: Category,
        cancelled: &impl Fn() -> bool,
    ) -> Stats {
        let mut value = Usage::default();
        let mut errors = self.errors.clone();
        let mut measured = 0;
        let mut seen = Vec::<PathBuf>::new();
        let mut targets: Vec<_> = self.targets.iter().collect();
        targets.sort_by_key(|target| target.relative.components().count());
        for target in targets {
            let path = target.path();
            if seen.iter().any(|ancestor| path.starts_with(ancestor)) {
                continue;
            }
            let mut entry = Usage::default();
            match target.inspect(&mut entry, cancelled) {
                Ok(()) => {
                    value.merge(&entry);
                    measurements.entries.push((category, path.clone(), entry));
                    seen.push(path);
                    measured += 1;
                }
                Err(err) => errors.push(format!("{}: {err}", path.display())),
            }
        }
        let entries = if self.native.is_some() {
            if self.size_unknown || self.targets.is_empty() || value.total() > 0 {
                None
            } else {
                Some(0)
            }
        } else {
            Some(measured + self.read_only.len())
        };
        let mut stats = Stats::new(
            entries,
            (!self.size_unknown).then(|| value.total()),
            self.note.clone(),
        );
        if !errors.is_empty() {
            stats.error = Some(errors.join("\n"));
        }
        stats
    }

    pub(super) fn execute(
        &self,
        category: Category,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Stats> {
        if cancelled() {
            return fail("Cleanup cancelled");
        }
        let _locks = if category == Category::CargoOld && !self.targets.is_empty() {
            Some(super::package_caches::cargo_locks(&dirs::owned_directory(
                &super::package_caches::cargo_home()?,
            )?)?)
        } else {
            None
        };
        if let Some(native) = &self.native {
            if !self.errors.is_empty() {
                return fail(self.errors.join("\n"));
            }
            let paths = self.paths();
            let mut stats = match native.execute(self, cancelled) {
                Ok(stats) => stats,
                Err(error) => {
                    let mut stats = Stats::new(None, None, &self.note);
                    stats.error = Some(error.to_string());
                    stats
                }
            };
            let status = if stats.error.is_some() {
                Status::Failed
            } else {
                Status::Done
            };
            stats.targets = paths
                .iter()
                .map(|path| TargetResult {
                    path: path.clone(),
                    status: status.clone(),
                    error: stats.error.clone(),
                })
                .collect();
            return Ok(stats);
        }
        let mut errors = self.errors.clone();
        let mut results: Vec<_> = self
            .read_only
            .iter()
            .map(|path| TargetResult {
                path: path.clone(),
                status: Status::Unavailable,
                error: Some("Archive is not writable by the session user".into()),
            })
            .collect();
        let mut removed = 0;
        let mut skipped = 0;
        let mut usage = Usage::default();
        for target in &self.targets {
            let path = target.path();
            if cancelled() {
                if errors
                    .last()
                    .is_none_or(|error| error != "Cleanup cancelled")
                {
                    errors.push("Cleanup cancelled".into());
                }
                results.push(TargetResult {
                    path,
                    status: Status::Empty,
                    error: Some("Cancelled".into()),
                });
                continue;
            }
            let mut entry = Usage::default();
            let result = target.inspect(&mut entry, cancelled).and_then(|()| {
                ensure_idle(&path, category)?;
                target.remove(cancelled)
            });
            let (status, error) = match result {
                Ok(true) => {
                    usage.merge(&entry);
                    removed += 1;
                    (Status::Done, None)
                }
                Ok(false) => {
                    skipped += 1;
                    (Status::Empty, None)
                }
                Err(error) if error.downcast_ref::<Errno>() == Some(&Errno::NOENT) => {
                    skipped += 1;
                    (Status::Empty, None)
                }
                Err(error) => {
                    errors.push(format!("{}: {error}", path.display()));
                    (Status::Failed, Some(error.to_string()))
                }
            };
            results.push(TargetResult {
                path,
                status,
                error,
            });
        }
        let mut stats = Stats::new(
            Some(removed),
            Some(usage.total()),
            format!("{skipped} already absent. {}", self.note),
        );
        if !errors.is_empty() {
            stats.error = Some(errors.join("\n"));
        }
        stats.targets = results;
        Ok(stats)
    }
}

pub(super) fn discover(
    category: Category,
    options: &Options,
    projects: &mut Option<projects::Projects>,
    cancelled: &impl Fn() -> bool,
) -> Result<Option<Plan>> {
    if category.project() || category == Category::CargoOld {
        if projects.is_none() {
            *projects = Some(projects::Projects::discover(options, cancelled)?);
        }
        let projects = projects.as_ref().unwrap();
        return if category == Category::CargoOld {
            Ok(packages::cargo(projects, cancelled)?.map(|mut plan| {
                plan.collapse();
                plan
            }))
        } else {
            let mut plan = projects.plan(category);
            plan.collapse();
            Ok(Some(plan))
        };
    }
    if category == Category::Thumbnails {
        let root = cache()?;
        let mut plan = Plan::new("Only the freedesktop thumbnail cache directories are included.");
        for name in ["normal", "large", "x-large", "xx-large", "fail"] {
            thumbnails(
                &root,
                &root.join("thumbnails").join(name),
                name == "fail",
                &mut plan,
                cancelled,
            )?;
        }
        return Ok(Some(plan));
    }
    Ok(packages::discover(category, cancelled)?.map(|mut plan| {
        plan.collapse();
        plan
    }))
}

fn thumbnails(
    root: &Path,
    directory: &Path,
    descend: bool,
    plan: &mut Plan,
    cancelled: &impl Fn() -> bool,
) -> Result<()> {
    use std::io::Read;
    let Some(dir) = storage::directory(directory)? else {
        return Ok(());
    };
    for item in fs::read_dir(storage::fd_path(&dir))? {
        if cancelled() {
            break;
        }
        let item = item?;
        let path = directory.join(item.file_name());
        if descend && item.file_type()?.is_dir() {
            thumbnails(root, &path, false, plan, cancelled)?;
        } else if item
            .file_name()
            .to_str()
            .and_then(|name| name.strip_suffix(".png"))
            .is_some_and(|name| name.len() == 32 && name.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            let mut signature = [0; 8];
            match storage::regular_at(&dir, &item.file_name()) {
                Ok(mut file) => {
                    if file.read_exact(&mut signature).is_ok() && signature == *b"\x89PNG\r\n\x1a\n"
                    {
                        plan.add(root, &path);
                    }
                }
                Err(err) => plan.errors.push(format!("{}: {err}", path.display())),
            }
        }
    }
    plan.targets.sort_by_key(Target::path);
    Ok(())
}

fn ensure_idle(path: &Path, category: Category) -> Result<()> {
    if category == Category::Thumbnails {
        return Ok(());
    }
    // Native caches may be in use from another checkout. Project cleanup also
    // checks open descriptors and working directories of build tools.
    let tools: &[&str] = match category {
        Category::CargoOld | Category::CargoTargets => &["cargo", "rustc", "rustdoc"],
        Category::PacmanOld | Category::AurCache => &["pacman", "makepkg", "yay", "paru"],
        Category::GoModules | Category::GoBuild | Category::GoTest | Category::GoFuzz => {
            &["go", "compile", "link"]
        }
        Category::BunCache => &["bun"],
        Category::NpmCache => &["npm", "npx"],
        Category::YarnCache => &["yarn", "corepack"],
        Category::PnpmCache => &["pnpm", "pnpr", "corepack"],
        _ => &[
            "node",
            "npm",
            "pnpm",
            "bun",
            "yarn",
            "next",
            "next-server",
            "turbo",
            "vite",
            "esbuild",
        ],
    };
    let parent = path.parent().unwrap_or(path);
    for process in fs::read_dir("/proc")?.flatten() {
        let name = process.file_name();
        if name.to_string_lossy().parse::<u32>().is_err() {
            continue;
        }
        let proc = process.path();
        let Ok(command) = fs::read_to_string(proc.join("comm")) else {
            continue;
        };
        let command = command.trim();
        let mut recognized = tools
            .iter()
            .any(|tool| command == *tool || command.starts_with(&format!("{tool} ")));
        if !recognized && command == "node" {
            recognized = fs::read(proc.join("cmdline")).is_ok_and(|args| {
                args.split(|&byte| byte == 0)
                    .skip(1)
                    .take(3)
                    .filter_map(|arg| Path::new(OsStr::from_bytes(arg)).file_stem()?.to_str())
                    .any(|name| {
                        tools
                            .iter()
                            .any(|tool| name == *tool || name == format!("{tool}-cli"))
                    })
            });
        }
        if !recognized {
            continue;
        }
        let cwd = fs::read_link(proc.join("cwd")).ok();
        let accesses_path = fs::read_dir(proc.join("fd"))
            .into_iter()
            .flatten()
            .flatten()
            .any(|fd| fs::read_link(fd.path()).is_ok_and(|file| file.starts_with(path)));
        let same_home = fs::read(proc.join("environ"))
            .ok()
            .and_then(|env| {
                env.split(|&c| c == 0).find_map(|var| {
                    var.strip_prefix(b"HOME=")
                        .map(|value| PathBuf::from(OsStr::from_bytes(value)))
                })
            })
            .is_none_or(|home| path.starts_with(home));
        if accesses_path
            || if category.project() {
                cwd.is_some_and(|cwd| cwd.starts_with(parent))
            } else {
                same_home
            }
        {
            return fail(format!(
                "Active {command} process, skipping {}",
                path.display()
            ));
        }
    }
    Ok(())
}

fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .current_dir(home().unwrap_or_else(|_| PathBuf::from("/")))
        .env("COREPACK_ENABLE_NETWORK", "0")
        .env("GOTOOLCHAIN", "local")
        .stdin(Stdio::null());
    command
}

fn configured_roots(options: &Options) -> Result<Vec<PathBuf>> {
    if !options.roots.is_empty() {
        return Ok(options.roots.clone());
    }
    if let Some(value) = std::env::var_os("ARCH_CLEAN_PROJECT_ROOTS") {
        return Ok(std::env::split_paths(&value).collect());
    }
    let config = crate::workflows::runtime::config()?.join("arch/clean.toml");
    if let Some(config) = storage::read_text(&config, 64 * 1024)? {
        #[derive(serde::Deserialize)]
        struct Config {
            project_roots: Vec<PathBuf>,
        }
        return Ok(toml::from_str::<Config>(&config)?.project_roots);
    }
    let root = home()?.join("Projects");
    Ok(if root.is_dir() {
        vec![root]
    } else {
        Vec::new()
    })
}
