use super::{Plan, Target, Usage, command, dirs, ensure_idle, projects::Projects, storage};
use crate::clean::{
    Category, Stats,
    package_caches::{cargo_home, executable, go_build_marker, query},
};
use crate::common::{Result, fail, home};
use crate::workflows::runtime::{cache, env_path};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Stdio,
};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Native {
    program: PathBuf,
    args: Vec<String>,
    env: Vec<(&'static str, PathBuf)>,
    category: Category,
    scope: PathBuf,
}

impl Native {
    fn new(program: PathBuf, category: Category, args: &[&str], scope: &Path) -> Self {
        Self {
            program,
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            env: Vec::new(),
            category,
            scope: scope.to_owned(),
        }
    }

    pub(super) fn execute(&self, plan: &Plan, cancelled: &impl Fn() -> bool) -> Result<Stats> {
        let mut before = Usage::default();
        for target in &plan.targets {
            target.inspect(&mut before, cancelled)?;
        }
        verified_directory(&self.scope)?;
        if self.category == Category::GoTest {
            storage::regular(&self.scope.join("testexpire.txt"), false)?;
        }
        ensure_idle(&self.scope, self.category)?;
        if cancelled() {
            return fail("Cleanup cancelled");
        }
        let mut process = command(&self.program);
        process
            .args(&self.args)
            .envs(self.env.iter().map(|(key, value)| (*key, value)));
        let scratch;
        if self.category == Category::YarnCache && self.args.iter().any(|arg| arg == "--mirror") {
            scratch = tempfile::tempdir()?;
            process.env("YARN_CACHE_FOLDER", scratch.path());
        }
        let status = process
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()?;
        if !status.status.success() {
            return fail(format!(
                "{}: {}",
                status.status,
                String::from_utf8_lossy(&status.stderr).trim()
            ));
        }
        let mut after = Usage::default();
        for target in &plan.targets {
            if let Some(current) = Target::new(&target.root, &target.path())? {
                current.inspect(&mut after, &|| false)?;
            }
        }
        Ok(Stats::new(
            None,
            (!plan.size_unknown).then(|| before.total().saturating_sub(after.total())),
            &plan.note,
        ))
    }
}

fn verified_directory(path: &Path) -> Result<rustix::fd::OwnedFd> {
    use rustix::fd::AsFd;
    use rustix::fs::fstat;
    let home = home()?;
    let relative = path.strip_prefix(&home)?;
    if relative.as_os_str().is_empty()
        || !relative
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
        || [
            ".ssh",
            ".gnupg",
            ".config",
            ".local/share/keyrings",
            ".rustup",
        ]
        .iter()
        .any(|name| relative.starts_with(name))
    {
        return fail("Cache must be in a dedicated user-owned directory");
    }
    let fd = dirs::open_dir(dirs::owned_directory(&home)?.as_fd(), relative)?;
    dirs::require_owner(&fstat(&fd)?)?;
    Ok(fd)
}

fn native_plan(path: &Path, measured: &Path, native: Native, note: &str) -> Result<Plan> {
    let mut plan = Plan::new(note);
    match verified_directory(path) {
        Err(err) if err.downcast_ref::<rustix::io::Errno>() == Some(&rustix::io::Errno::NOENT) => {
            return Ok(plan);
        }
        result => {
            result?;
        }
    }
    if measured != path && !measured.is_dir() {
        return Ok(plan);
    }
    if fs::read_dir(measured)?.next().is_none() {
        return Ok(plan);
    }
    let root = measured.parent().ok_or("Cache has no parent")?;
    plan.add(root, measured);
    if !plan.targets.is_empty() {
        plan.note.push_str(&format!(
            " Command: {} {}",
            native.program.display(),
            native.args.join(" ")
        ));
        plan.native = Some(native);
    }
    Ok(plan)
}

pub(super) fn discover(category: Category, cancelled: &impl Fn() -> bool) -> Result<Option<Plan>> {
    let name = match category {
        Category::BunCache => "bun",
        Category::NpmCache => "npm",
        Category::PnpmCache => "pnpm",
        Category::YarnCache => "yarn",
        Category::GoModules | Category::GoBuild | Category::GoTest | Category::GoFuzz => "go",
        Category::PacmanOld => return pacman(cancelled),
        Category::AurCache => return aur(cancelled),
        _ => return Ok(None),
    };
    let Some(program) = executable(name) else {
        return Ok(None);
    };
    let mut tool = command(&program);
    let plan = match category {
        Category::BunCache => {
            let path = PathBuf::from(query(tool.args(["pm", "cache"]))?);
            if path.join("links").exists() {
                return fail(
                    "Bun global-store links are in use or present. Clearing this cache would break installed dependencies.",
                );
            }
            if path == home()? {
                return fail("Refusing to clean Bun at the home directory");
            }
            if !path.ends_with("install/cache") && path.exists() {
                let recognized = fs::read_dir(&path)?
                    .filter_map(|entry| entry.ok())
                    .any(|entry| {
                        entry
                            .file_name()
                            .to_str()
                            .is_some_and(|name| name.contains('@'))
                            && entry.path().join("package.json").is_file()
                    });
                if !recognized {
                    return fail("Unrecognized custom Bun cache layout");
                }
            }
            let mut native = Native::new(program, category, &["pm", "cache", "rm"], &path);
            native.env.push(("BUN_INSTALL_CACHE_DIR", path.clone()));
            native_plan(&path, &path, native, "Bun package downloads.")?
        }
        Category::NpmCache => {
            let path = PathBuf::from(query(tool.args(["config", "get", "cache"]))?);
            let mut native = Native::new(program, category, &["cache", "clean", "--force"], &path);
            native.env.push(("npm_config_cache", path.clone()));
            native_plan(
                &path,
                &path.join("_cacache"),
                native,
                "npm content-addressed download cache.",
            )?
        }
        Category::PnpmCache => {
            let path = PathBuf::from(query(tool.args(["store", "path"]))?);
            let mut plan = Plan::new(
                "pnpm determines unreferenced entries during prune. The exact entries and disk savings are unavailable before execution.",
            );
            if path.exists() {
                verified_directory(&path)?;
                if !path.join("files").is_dir()
                    && !path.join("index").is_dir()
                    && !path.join("index.db").is_file()
                {
                    return fail("Could not verify the configured pnpm store layout");
                }
                let mut native = Native::new(program, category, &["store", "prune"], &path);
                let root = path.parent().ok_or("pnpm store has no parent")?;
                native.env.push(("npm_config_store_dir", root.to_owned()));
                if Path::new(&query(
                    command(&native.program)
                        .env("npm_config_store_dir", root)
                        .args(["store", "path"]),
                )?) != path
                {
                    return fail("Could not pin the configured pnpm store");
                }
                plan.paths.push(path);
                plan.size_unknown = true;
                plan.native = Some(native);
            }
            plan
        }
        Category::YarnCache => {
            let version = query(tool.arg("--version"))?;
            let major = version
                .split('.')
                .next()
                .and_then(|s| s.parse::<u32>().ok())
                .ok_or("Unknown Yarn version")?;
            if major == 1 {
                let path = PathBuf::from(query(command(&program).args(["cache", "dir"]))?);
                let root = path.parent().ok_or("Invalid Yarn cache path")?;
                if !path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(version_dir)
                {
                    return fail("Unrecognized Yarn Classic cache layout");
                }
                let mut native = Native::new(program, category, &["cache", "clean"], &path);
                native.env.push(("YARN_CACHE_FOLDER", root.to_owned()));
                native_plan(&path, &path, native, "Yarn Classic global cache.")?
            } else {
                let global = PathBuf::from(query(command(&program).args([
                    "config",
                    "get",
                    "globalFolder",
                ]))?);
                let path = global.join("cache");
                let mut native =
                    Native::new(program, category, &["cache", "clean", "--mirror"], &path);
                native.env.push(("YARN_GLOBAL_FOLDER", global.clone()));
                native
                    .env
                    .push(("YARN_ENABLE_GLOBAL_CACHE", PathBuf::from("false")));
                native
                    .env
                    .push(("YARN_ENABLE_MIRROR", PathBuf::from("true")));
                native_plan(&path, &path, native, "Yarn global mirror.")?
            }
        }
        Category::GoModules | Category::GoBuild | Category::GoTest | Category::GoFuzz => {
            let is_mod = category == Category::GoModules;
            let key = if is_mod { "GOMODCACHE" } else { "GOCACHE" };
            let value = query(tool.args(["env", key]))?;
            let path = PathBuf::from(&value);
            let mut plan = Plan::new("Go cache is absent or disabled.");
            if value == "off" || !path.exists() {
                return Ok(Some(plan));
            }
            let fd = verified_directory(&path)?;
            if is_mod && !path.join("cache/download").is_dir() || !is_mod && !go_build_marker(&fd) {
                return fail("Unrecognized Go cache layout");
            }
            let flag = match category {
                Category::GoModules => "-modcache",
                Category::GoBuild => "-cache",
                Category::GoFuzz => "-fuzzcache",
                _ => "-testcache",
            };
            let mut native = Native::new(program, category, &["clean", flag], &path);
            native.env.push((key, path.clone()));
            match category {
                Category::GoTest => {
                    plan.note = "Go marks previous test results expired. This operation does not directly release disk space.".into();
                    if !go_has_cache_entries(&path)? {
                        return Ok(Some(plan));
                    }
                    let expiration = path.join("testexpire.txt");
                    storage::regular(&expiration, false)?;
                    plan.paths.push(expiration);
                    plan.native = Some(native);
                    plan
                }
                Category::GoBuild => {
                    plan.note = "Go build cache shards and access log.".into();
                    for entry in fs::read_dir(&path)? {
                        if cancelled() {
                            break;
                        }
                        let entry = entry?;
                        if go_shard(&entry) || entry.file_name() == "log.txt" {
                            plan.add(&path, &entry.path());
                        }
                    }
                    if !plan.targets.is_empty() {
                        plan.native = Some(native);
                    }
                    plan
                }
                Category::GoFuzz => {
                    native_plan(&path, &path.join("fuzz"), native, "Go fuzzing cache.")?
                }
                _ => native_plan(&path, &path, native, "Go module download cache.")?,
            }
        }
        _ => unreachable!(),
    };
    Ok(Some(plan))
}

fn go_shard(item: &fs::DirEntry) -> bool {
    item.file_name().to_str().is_some_and(|name| {
        name.len() == 2
            && name
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}

fn go_has_cache_entries(path: &Path) -> Result<bool> {
    for item in fs::read_dir(path)? {
        let item = item?;
        if go_shard(&item)
            && item.file_type()?.is_dir()
            && fs::read_dir(item.path())?.next().is_some()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn version_dir(name: &str) -> bool {
    name.strip_prefix('v')
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn stable_version(version: &str) -> Option<(u64, u64, u64)> {
    let mut parts = version.split('.');
    let parsed = (
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    );
    parts.next().is_none().then_some(parsed)
}

pub(super) fn cargo(projects: &Projects, cancelled: &impl Fn() -> bool) -> Result<Option<Plan>> {
    if executable("cargo").is_none() {
        return Ok(None);
    }
    let mut plan = Plan::new(
        "Keeps each registry's latest release and all versions named in discovered Cargo.lock files. Pre-releases and unverified entries are retained.",
    );
    if !projects.complete() || projects.cargo_unverified {
        return fail(
            "Cargo project references could not be fully verified. Add the project roots and generate missing Cargo.lock files before pruning.",
        );
    }
    let root = cargo_home()?;
    let archives = root.join("registry/cache");
    if !archives.exists() {
        return Ok(Some(plan));
    }
    verified_directory(&root)?;
    verified_directory(&archives)?;
    for registry in fs::read_dir(&archives)? {
        if cancelled() {
            break;
        }
        let registry = registry?;
        let dir = registry.path();
        if !registry.file_type()?.is_dir() {
            continue;
        }
        verified_directory(&dir)?;
        let mut crates: BTreeMap<String, Vec<_>> = BTreeMap::new();
        for archive in fs::read_dir(&dir)? {
            if cancelled() {
                break;
            }
            let archive = archive?;
            let filename = archive.file_name();
            let Some(stem) = filename
                .to_str()
                .and_then(|name| name.strip_suffix(".crate"))
            else {
                continue;
            };
            let Some((name, version)) = stem.rsplit_once('-') else {
                continue;
            };
            let Some(order) = stable_version(version) else {
                continue;
            };
            if !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                || !archive.file_type()?.is_file()
            {
                continue;
            }
            let Some(mut checked) = storage::regular(&archive.path(), false)? else {
                continue;
            };
            let mut signature = [0; 2];
            if checked.read_exact(&mut signature).is_err() || signature != [0x1f, 0x8b] {
                continue;
            }
            crates.entry(name.into()).or_default().push((
                order,
                version.to_owned(),
                archive.path(),
                stem.to_owned(),
            ));
        }
        for (name, mut versions) in crates {
            versions.sort_by(|a, b| b.0.cmp(&a.0));
            for (_, version, archive, stem) in versions.into_iter().skip(1) {
                if projects.references.contains(&(name.clone(), version)) {
                    continue;
                }
                plan.add(&root, &archive);
                let extracted = root
                    .join("registry/src")
                    .join(registry.file_name())
                    .join(stem);
                if let Some(ok) = storage::read_text(&extracted.join(".cargo-ok"), 4096)?
                    && serde_json::from_str::<serde_json::Value>(&ok)
                        .is_ok_and(|value| value["v"] == 1)
                {
                    plan.add(&root, &extracted);
                }
            }
        }
    }
    plan.targets.sort_by(|a, b| a.relative.cmp(&b.relative));
    Ok(Some(plan))
}

fn archive_parts(filename: &str) -> Option<(&str, String)> {
    let (stem, extension) = filename.rsplit_once(".pkg.tar")?;
    if !matches!(
        extension,
        "" | ".zst" | ".xz" | ".gz" | ".bz2" | ".lrz" | ".lzo" | ".Z" | ".lz4" | ".lz"
    ) {
        return None;
    }
    let mut parts = stem.rsplitn(4, '-');
    let arch = parts.next()?;
    let release = parts.next()?;
    let version = parts.next()?;
    let package = parts.next()?;
    if arch.is_empty() || release.is_empty() || version.is_empty() || package.is_empty() {
        return None;
    }
    Some((package, format!("{version}-{release}")))
}

fn pacman(cancelled: &impl Fn() -> bool) -> Result<Option<Plan>> {
    let (Some(program), Some(config), Some(compare)) = (
        executable("pacman"),
        executable("pacman-conf"),
        executable("vercmp"),
    ) else {
        return Ok(None);
    };
    let installed = query(command(&program).arg("-Q"))?;
    let installed: BTreeMap<_, _> = installed
        .lines()
        .filter_map(|line| line.split_once(' '))
        .collect();
    let compare =
        |a: &str, b: &str| -> Result<i32> { Ok(query(command(&compare).args([a, b]))?.parse()?) };
    let mut plan = Plan::new(
        "Keeps the newest archive and the installed version. System-owned archives require existing write access and are shown as unavailable.",
    );
    let mut packages: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for root in query(command(&config).arg("CacheDir"))?
        .lines()
        .map(PathBuf::from)
    {
        if cancelled() {
            break;
        }
        if !root.is_absolute()
            || root == Path::new("/")
            || fs::canonicalize(&root).ok().as_ref() != Some(&root)
        {
            continue;
        }
        for file in fs::read_dir(root)? {
            let file = file?;
            let name = file.file_name();
            if let Some((package, _)) = name.to_str().and_then(archive_parts)
                && file.file_type()?.is_file()
            {
                packages
                    .entry(package.into())
                    .or_default()
                    .push(file.path());
            }
        }
    }
    for (package, paths) in packages {
        if cancelled() {
            break;
        }
        if paths.len() < 2 {
            continue;
        }
        let parsed = (|| -> Result<Vec<(String, PathBuf)>> {
            let mut versions = Vec::with_capacity(paths.len());
            for batch in paths.chunks(48) {
                let output = query(command(&program).args(["-Qp", "--"]).args(batch))?;
                let mut rows = output.lines();
                for path in batch {
                    let (name, version) = rows
                        .next()
                        .and_then(|row| row.split_once(' '))
                        .ok_or("Could not verify the cached package version")?;
                    if name != package || version.is_empty() {
                        return fail("Package archive identity does not match its file name");
                    }
                    versions.push((version.to_owned(), path.clone()));
                }
                if rows.next().is_some() {
                    return fail("Unexpected package metadata from pacman");
                }
            }
            Ok(versions)
        })();
        let versions = match parsed {
            Ok(versions) => versions,
            Err(error) => {
                plan.errors.push(format!("{package}: {error}"));
                continue;
            }
        };
        let mut latest = &versions[0].0;
        for (version, _) in &versions[1..] {
            if compare(version, latest)? > 0 {
                latest = version;
            }
        }
        for (version, path) in &versions {
            if compare(version, latest)? >= 0
                || installed
                    .get(package.as_str())
                    .map(|v| compare(version, v))
                    .transpose()?
                    == Some(0)
            {
                continue;
            }
            let root = path.parent().unwrap();
            if verified_directory(root).is_ok() {
                plan.add(root, path);
                let signature = path.with_file_name(format!(
                    "{}.sig",
                    path.file_name().unwrap().to_string_lossy()
                ));
                plan.add(root, &signature);
            } else {
                plan.read_only.push(path.clone());
            }
        }
    }
    plan.targets.sort_by(|a, b| a.path().cmp(&b.path()));
    plan.read_only.sort();
    Ok(Some(plan))
}

fn aur(cancelled: &impl Fn() -> bool) -> Result<Option<Plan>> {
    let mut plan = Plan::new(
        "Includes built package archives from yay and paru. AUR checkout files and configuration are kept.",
    );
    let mut available = false;
    for (helper, root) in [
        ("yay", cache()?.join("yay")),
        ("paru", cache()?.join("paru/clone")),
    ] {
        if executable(helper).is_none() {
            continue;
        }
        available = true;
        let configured = if helper == "yay" {
            let config = crate::workflows::runtime::config()?.join("yay/config.json");
            storage::read_text(&config, 128 * 1024)?
                .map(|text| serde_json::from_str::<serde_json::Value>(&text))
                .transpose()?
                .and_then(|value| value["buildDir"].as_str().map(PathBuf::from))
        } else {
            env_path("PARU_CONF")
                .or_else(|| {
                    crate::workflows::runtime::config()
                        .ok()
                        .map(|path| path.join("paru/paru.conf"))
                })
                .filter(|path| path.exists())
                .map(|path| storage::read_text(&path, 128 * 1024))
                .transpose()?
                .flatten()
                .and_then(|text| {
                    text.lines()
                        .filter_map(|line| line.split_once('='))
                        .find_map(|(key, value)| {
                            (key.trim().eq_ignore_ascii_case("CloneDir"))
                                .then(|| PathBuf::from(value.trim()))
                        })
                })
        };
        let root = if helper == "paru" {
            env_path("AURDEST").or(configured).unwrap_or(root)
        } else {
            configured.unwrap_or(root)
        };
        if !root.exists() {
            continue;
        }
        verified_directory(&root)?;
        for checkout in fs::read_dir(&root)? {
            if cancelled() {
                break;
            }
            let checkout = checkout?;
            if !checkout.file_type()?.is_dir() || !checkout.path().join("PKGBUILD").is_file() {
                continue;
            }
            verified_directory(&checkout.path())?;
            for file in fs::read_dir(checkout.path())? {
                let file = file?;
                if file.file_type()?.is_file()
                    && file.file_name().to_str().and_then(archive_parts).is_some()
                {
                    plan.add(&root, &file.path());
                }
            }
        }
    }
    plan.targets.sort_by(|a, b| a.path().cmp(&b.path()));
    Ok(available.then_some(plan))
}
