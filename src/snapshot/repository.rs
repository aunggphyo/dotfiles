//! Refresh the install manifest without reading the active desktop.
use crate::common::*;
use std::{
    collections::{BTreeSet, HashSet},
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

const ROOTS: [&str; 4] = [
    ".config",
    "assets/icons",
    "assets/hyprlock",
    "assets/wallpapers",
];

pub fn rebuild(args: &[String]) -> Result<()> {
    match args {
        [] => refresh(&repo().canonicalize()?),
        [a] if a == "--help" || a == "-h" => {
            println!(
                "Usage: arch snapshot\nRebuild snapshot.json from repository files. Use arch capture to import desktop settings."
            );
            Ok(())
        }
        _ => fail("Usage: arch snapshot (use arch capture for --source-home or --output)"),
    }
}

fn excluded(path: &Path) -> bool {
    // Zen assets are deployed into the detected profile by the installer.
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    path.starts_with(".config/zen")
        || path.starts_with(".config/arch/calendar")
        || path.starts_with(".config/pulse")
        || path
            .components()
            .any(|c| matches!(c.as_os_str().to_str(), Some(".git" | "__pycache__")))
        || matches!(
            name,
            ".DS_Store" | ".env" | "credentials.json" | "token.json" | "tokens.json"
        )
        || name.starts_with("client_secret_")
        || name.ends_with(".pyc")
}

fn candidates(root: &Path) -> Result<BTreeSet<PathBuf>> {
    let mut paths = BTreeSet::new();
    for dir in ROOTS {
        let path = root.join(dir);
        check_parents(root, &path)?;
        if is_link(&path) {
            return fail(format!("Unsafe snapshot directory: {dir}"));
        }
    }
    if root.join(".git").try_exists()? {
        // Ask Git for ignore rules only. All hashes and modes come from disk.
        let output = Command::new("git")
            .current_dir(root)
            .args([
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
                "--",
            ])
            .args(ROOTS)
            .output()?;
        if !output.status.success() {
            return fail("Cannot enumerate repository files with git ls-files");
        }
        for name in output.stdout.split(|b| *b == 0).filter(|n| !n.is_empty()) {
            let path = Path::new(std::str::from_utf8(name)?);
            if !excluded(path) {
                paths.insert(path.to_owned());
            }
        }
    } else {
        // Source archives can be installed without Git metadata.
        for dir in ROOTS {
            for file in walk(&root.join(dir))? {
                let path = file.strip_prefix(root)?;
                if !excluded(path) {
                    paths.insert(path.to_owned());
                }
            }
        }
    }
    for (file, _) in SSH_DESKTOP_FILES {
        if root.join(file).is_file() {
            paths.insert(PathBuf::from(file));
        }
    }
    Ok(paths)
}

fn refresh(root: &Path) -> Result<()> {
    let manifest = root.join("snapshot.json");
    if is_link(&manifest) {
        return fail("Refusing to replace a symlinked snapshot.json");
    }
    let original = fs::read(&manifest)?;
    let old: Manifest = serde_json::from_slice(&original)?;
    if old.format != 1 {
        return fail("Unsupported snapshot format");
    }
    let mut paths = candidates(root)?;
    let mut ordered = Vec::new();
    for entry in old.files {
        valid_path(&entry.path)?;
        let path = PathBuf::from(entry.path);
        if paths.remove(&path) {
            ordered.push(path)
        }
    }
    ordered.extend(paths);
    let mut files = Vec::new();
    let mut destinations = HashSet::new();
    for path in ordered {
        let src = root.join(&path);
        check_parents(root, &src)?;
        let metadata = match fs::symlink_metadata(&src) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        if metadata.is_dir() {
            continue;
        }
        if metadata.is_symlink() {
            let resolved = src.canonicalize()?;
            let target = resolved
                .strip_prefix(root)
                .map_err(|_| "Symlink escapes the repository")?;
            if fs::read_link(&src)?.is_absolute()
                || excluded(target)
                || !ROOTS.iter().any(|r| target.starts_with(r))
            {
                return fail(format!("Invalid snapshot link: {}", path.display()));
            }
        } else if !metadata.is_file() {
            return fail(format!("Unsupported snapshot file: {}", path.display()));
        }
        if !destinations.insert(installation_path(&path)) {
            return fail(format!("Duplicate install destination: {}", path.display()));
        }
        files.push(Entry::from_file(root, &src)?);
    }
    if files.is_empty() {
        return fail("No deployable files found. Existing snapshot retained");
    }
    let count = files.len();
    let mut bytes = serde_json::to_vec_pretty(&Manifest { format: 1, files })?;
    bytes.push(b'\n');
    if original == bytes {
        println!("Snapshot unchanged ({count} entries).");
        return Ok(());
    }
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    tmp.as_file()
        .set_permissions(fs::Permissions::from_mode(mode(&manifest)?))?;
    tmp.write_all(&bytes)?;
    tmp.persist(manifest)?;
    println!("Updated snapshot.json ({count} entries).");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{MetadataExt, symlink};

    #[test]
    fn refresh_discovers_changes_without_touching_sources() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let config = root.join(".config");
        fs::create_dir_all(config.join("arch/calendar")).unwrap();
        fs::write(config.join("arch/calendar/credentials.json"), "private").unwrap();
        fs::write(config.join("readme.md"), "repository docs").unwrap();
        fs::write(root.join("readme.md"), "project docs").unwrap();
        let manifest = root.join("snapshot.json");
        write_json(
            &manifest,
            &Manifest {
                format: 1,
                files: vec![],
            },
        )
        .unwrap();
        refresh(root).unwrap();
        let first = fs::metadata(&manifest).unwrap().ino();
        refresh(root).unwrap();
        assert_eq!(first, fs::metadata(&manifest).unwrap().ino());
        let entries = crate::install::entries(root).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, ".config/readme.md");
        fs::remove_file(config.join("readme.md")).unwrap();
        fs::write(config.join("theme"), "new").unwrap();
        symlink("theme", config.join("selected")).unwrap();
        refresh(root).unwrap();
        let entries = crate::install::entries(root).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].link.as_deref(), Some("theme"));
        fs::write(config.join("theme"), "edited").unwrap();
        refresh(root).unwrap();
        assert!(crate::install::entries(root).is_ok());
        assert_eq!(fs::read_to_string(config.join("theme")).unwrap(), "edited");
        let before = fs::read(&manifest).unwrap();
        symlink("../readme.md", config.join("unsafe")).unwrap();
        assert!(refresh(root).is_err());
        assert_eq!(fs::read(&manifest).unwrap(), before);
    }
}
