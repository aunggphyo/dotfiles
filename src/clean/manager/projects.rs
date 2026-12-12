use super::{Plan, configured_roots, dirs, storage};
use crate::clean::{Category, Options};
use crate::common::{Result, fail, home};
use rustix::{
    fd::AsFd,
    fs::{Dir, FileType, fstat},
};
use std::{
    collections::{BTreeMap, HashSet},
    ffi::OsStr,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

#[derive(Clone)]
struct Workspace {
    path: PathBuf,
    members: Vec<glob::Pattern>,
    excluded: Vec<glob::Pattern>,
}

impl Workspace {
    fn new(path: &Path, config: &toml::Value) -> Result<Self> {
        let patterns = |key: &str| -> Result<Vec<glob::Pattern>> {
            config
                .get(key)
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
                .map(|pattern| {
                    Ok(glob::Pattern::new(
                        pattern.as_str().ok_or("Invalid workspace member")?,
                    )?)
                })
                .collect()
        };
        Ok(Self {
            path: path.to_owned(),
            members: patterns("members")?,
            excluded: patterns("exclude")?,
        })
    }

    fn contains(&self, path: &Path) -> bool {
        let Ok(path) = path.strip_prefix(&self.path) else {
            return false;
        };
        let matches = |pattern: &glob::Pattern| {
            pattern.matches_path_with(
                path,
                glob::MatchOptions {
                    require_literal_separator: true,
                    ..glob::MatchOptions::new()
                },
            )
        };
        self.members.iter().any(matches) && !self.excluded.iter().any(matches)
    }
}

#[derive(Default)]
pub(in crate::clean) struct Projects {
    paths: BTreeMap<Category, Vec<(PathBuf, PathBuf)>>,
    pub(super) references: HashSet<(String, String)>,
    errors: Vec<String>,
    pub(super) cargo_unverified: bool,
}

impl Projects {
    pub(super) fn discover(options: &Options, cancelled: &impl Fn() -> bool) -> Result<Self> {
        let home_path = home()?;
        let home = dirs::owned_directory(&home_path)?;
        let mut roots = configured_roots(options)?;
        roots.sort();
        roots.dedup();
        let mut projects = Self::default();
        let mut scanned: Vec<PathBuf> = Vec::new();
        for root in roots {
            if cancelled() {
                return fail("Scan cancelled");
            }
            if scanned.iter().any(|path| root.starts_with(path)) {
                continue;
            }
            let relative = match root.strip_prefix(&home_path) {
                Ok(path)
                    if !path.as_os_str().is_empty()
                        && path
                            .components()
                            .all(|c| matches!(c, std::path::Component::Normal(_)))
                        && ![
                            ".ssh", ".gnupg", ".config", ".local", ".cache", ".cargo", ".rustup",
                        ]
                        .iter()
                        .any(|name| path.starts_with(name)) =>
                {
                    path
                }
                _ => {
                    projects
                        .errors
                        .push(format!("Unsafe project root {}", root.display()));
                    continue;
                }
            };
            match dirs::open_dir(home.as_fd(), relative) {
                Ok(fd) => {
                    projects.walk(&root, &root, &fd, false, &[], cancelled);
                    scanned.push(root);
                }
                Err(error) => projects.errors.push(format!("{}: {error}", root.display())),
            }
        }
        for paths in projects.paths.values_mut() {
            paths.sort_by(|a, b| a.1.cmp(&b.1));
            paths.dedup_by(|a, b| a.1 == b.1);
        }
        Ok(projects)
    }

    pub(super) fn complete(&self) -> bool {
        self.errors.is_empty()
    }

    pub(super) fn plan(&self, category: Category) -> Plan {
        let mut plan = Plan::new(
            "Generated data under the configured project roots. Running builds may cause targets to be skipped.",
        );
        plan.errors.clone_from(&self.errors);
        for (root, path) in self.paths.get(&category).into_iter().flatten() {
            plan.add(root, path);
        }
        plan
    }

    fn walk(
        &mut self,
        root: &Path,
        path: &Path,
        dir: &rustix::fd::OwnedFd,
        in_node: bool,
        workspaces: &[Workspace],
        cancelled: &impl Fn() -> bool,
    ) {
        if cancelled() {
            return;
        }
        if let Err(error) = self.visit(root, path, dir, in_node, workspaces, cancelled) {
            self.errors.push(format!("{}: {error}", path.display()));
        }
    }

    fn visit(
        &mut self,
        root: &Path,
        path: &Path,
        dir: &rustix::fd::OwnedFd,
        in_node: bool,
        workspaces: &[Workspace],
        cancelled: &impl Fn() -> bool,
    ) -> Result<()> {
        dirs::require_owner(&fstat(dir)?)?;
        let has = |name: &str| {
            path.join(name)
                .symlink_metadata()
                .is_ok_and(|meta| meta.is_file())
        };
        let node = in_node || has("package.json");
        let cargo = has("Cargo.toml");
        let has_lock =
            if let Some(lock) = storage::read_text(&path.join("Cargo.lock"), 16 * 1024 * 1024)? {
                let data: toml::Value = toml::from_str(&lock)?;
                let packages = data
                    .get("package")
                    .and_then(toml::Value::as_array)
                    .ok_or("Cargo lockfile has no package records")?;
                for package in packages {
                    let name = package
                        .get("name")
                        .and_then(toml::Value::as_str)
                        .ok_or("Cargo lock entry has no package name")?;
                    let version = package
                        .get("version")
                        .and_then(toml::Value::as_str)
                        .ok_or("Cargo lock entry has no package version")?;
                    self.references.insert((name.into(), version.into()));
                }
                true
            } else {
                false
            };
        if cargo && !has_lock && !workspaces.iter().any(|workspace| workspace.contains(path)) {
            self.cargo_unverified = true;
        }
        let mut nested = Vec::new();
        let workspaces = if cargo
            && has_lock
            && let Some(manifest) = storage::read_text(&path.join("Cargo.toml"), 1024 * 1024)?
            && let Ok(manifest) = toml::from_str::<toml::Value>(&manifest)
            && let Some(workspace) = manifest.get("workspace")
        {
            nested.extend_from_slice(workspaces);
            nested.push(Workspace::new(path, workspace)?);
            &nested
        } else {
            workspaces
        };
        if cargo {
            for name in ["CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR"] {
                if let Some(destination) = std::env::var_os(name) {
                    self.custom(
                        root,
                        path,
                        Path::new(&destination),
                        Category::CargoTargets,
                        ".rustc_info.json",
                    );
                }
            }
            for name in [".cargo/config.toml", ".cargo/config"] {
                if let Some(config) = storage::read_text(&path.join(name), 128 * 1024)?
                    && let Ok(config) = toml::from_str::<toml::Value>(&config)
                    && let Some(destination) = config
                        .get("build")
                        .and_then(|build| build.get("target-dir"))
                        .and_then(toml::Value::as_str)
                {
                    self.custom(
                        root,
                        path,
                        Path::new(destination),
                        Category::CargoTargets,
                        ".rustc_info.json",
                    );
                }
            }
        }
        if has("package.json") {
            for (names, key, category, marker) in [
                (
                    &["next.config.js", "next.config.mjs", "next.config.ts"][..],
                    "distDir",
                    Category::NextBuild,
                    "build-manifest.json",
                ),
                (
                    &["vite.config.js", "vite.config.mjs", "vite.config.ts"][..],
                    "cacheDir",
                    Category::ViteBuild,
                    "deps/_metadata.json",
                ),
                (
                    &["turbo.json"][..],
                    "\"cacheDir\"",
                    Category::TurboBuild,
                    "",
                ),
            ] {
                for name in names {
                    if let Some(config) = storage::read_text(&path.join(name), 128 * 1024)?
                        && let Some(destination) = literal(&config, key)
                    {
                        self.custom(root, path, Path::new(destination), category, marker);
                    }
                }
            }
        }

        for item in Dir::read_from(dir)? {
            if cancelled() {
                break;
            }
            let item = item?;
            let name = item.file_name().to_bytes();
            if matches!(name, b"." | b".." | b".git" | b".hg" | b".svn")
                || !matches!(item.file_type(), FileType::Directory | FileType::Unknown)
            {
                continue;
            }
            let child = path.join(OsStr::from_bytes(name));
            let kind = match name {
                b"node_modules" => {
                    self.add(root, &child, Category::NodeModules);
                    self.add(root, &child.join(".vite"), Category::ViteBuild);
                    continue;
                }
                b".next"
                    if node
                        && (child.join("build-manifest.json").is_file()
                            || child.join("cache").is_dir()) =>
                {
                    Some(Category::NextBuild)
                }
                b".turbo" if node && (has("turbo.json") || child.join("cache").is_dir()) => {
                    Some(Category::TurboBuild)
                }
                b".vite" if node && child.join("deps/_metadata.json").is_file() => {
                    Some(Category::ViteBuild)
                }
                b"target"
                    if cargo
                        && (child.join(".rustc_info.json").is_file()
                            || child.join("CACHEDIR.TAG").is_file()) =>
                {
                    Some(Category::CargoTargets)
                }
                _ => None,
            };
            if let Some(kind) = kind {
                self.add(root, &child, kind);
                continue;
            }
            if name.starts_with(b".") || name == b"vendor" {
                continue;
            }
            match dirs::open_dir(dir.as_fd(), Path::new(OsStr::from_bytes(name))) {
                Ok(child_fd) => self.walk(root, &child, &child_fd, node, workspaces, cancelled),
                Err(
                    rustix::io::Errno::NOENT
                    | rustix::io::Errno::XDEV
                    | rustix::io::Errno::LOOP
                    | rustix::io::Errno::NOTDIR,
                ) => {}
                Err(err) => self.errors.push(format!("{}: {err}", child.display())),
            }
        }
        Ok(())
    }

    fn add(&mut self, root: &Path, path: &Path, category: Category) {
        self.paths
            .entry(category)
            .or_default()
            .push((root.to_owned(), path.to_owned()));
    }

    fn custom(
        &mut self,
        root: &Path,
        project: &Path,
        configured: &Path,
        category: Category,
        marker: &str,
    ) {
        let path = project.join(configured);
        if path.starts_with(root)
            && path != root
            && path != project
            && !project.starts_with(&path)
            && !path
                .components()
                .any(|c| c == std::path::Component::ParentDir)
            && !path.file_name().is_some_and(|name| {
                [
                    "src", "app", "pages", "public", "assets", "lib", "crates", "tests", ".git",
                ]
                .iter()
                .any(|protected| name == *protected)
            })
            && !path.join("package.json").exists()
            && !path.join("Cargo.toml").exists()
            && if marker.is_empty() {
                path.join("cache").is_dir()
            } else {
                path.join(marker).is_file()
            }
        {
            self.add(root, &path, category);
        }
    }
}

fn literal<'a>(config: &'a str, key: &str) -> Option<&'a str> {
    let (_, value) = config.split_once(key)?;
    let value = value.trim_start().strip_prefix(':')?.trim_start();
    let quote = value.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    let (value, _) = value[1..].split_once(quote)?;
    (!value.is_empty() && !value.contains(['\\', '$'])).then_some(value)
}
