use crate::common::{Result, fail, repo};
use std::{fs, io::Write, process::Command};

const USAGE: &str = "Usage: arch update [--retry]
Fetch origin/main and fast-forward a clean main checkout when behind.
Build the release CLI and run its full desktop install --apply with backups.
Merge local text settings against the previous checkout. Local conflicts win.
Use --retry to repeat the build and installation after a failed update.
Use arch snapshot to rebuild snapshot.json after editing repository files.";

pub fn run(args: &[String]) -> Result<()> {
    let retry = match args {
        [] => false,
        [flag] if flag == "--retry" => true,
        [flag] if matches!(flag.as_str(), "-h" | "--help") => {
            println!("{USAGE}");
            return Ok(());
        }
        _ => return fail(USAGE),
    };
    let root = repo().canonicalize()?;
    let git = |args: &[&str]| -> Result<String> {
        let out = Command::new("git").current_dir(&root).args(args).output()?;
        if !out.status.success() {
            return fail(format!(
                "git {} failed: {}",
                args[0],
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(String::from_utf8(out.stdout)?.trim().to_owned())
    };
    if !root.join(".git").exists() || git(&["branch", "--show-current"])? != "main" {
        return fail(format!("Expected a main checkout at {}", root.display()));
    }
    println!("Checking {} against origin/main…", root.display());
    // Split pull into fetch and merge so only the inspected revision can be applied.
    git(&[
        "fetch",
        "origin",
        "refs/heads/main:refs/remotes/origin/main",
    ])?;
    let target = git(&["rev-parse", "refs/remotes/origin/main"])?;
    let head = git(&["rev-parse", "HEAD"])?;
    if head == target && !retry {
        println!("Already up to date.");
        return Ok(());
    }
    if git(&["rev-list", "--count", &format!("{target}..HEAD")])? != "0" {
        return fail(
            "Local main is ahead of or has diverged from origin/main. Review local commits first.",
        );
    }
    if !git(&["status", "--porcelain", "--untracked-files=normal"])?.is_empty() {
        return fail(
            "Local changes found. Review git status and save your changes before updating.",
        );
    }
    // Keep the original revision across a failed build or partial installation.
    let home = crate::common::home()?.canonicalize()?;
    let pending = home.join(".local/state/arch/update-base");
    crate::common::check_parents(&home, &pending)?;
    let base = match fs::read_to_string(&pending) {
        Ok(value) => {
            if !matches!(value.len(), 40 | 64) || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
                return fail("Invalid saved update revision");
            }
            git(&["merge-base", "--is-ancestor", &value, &head])?;
            value
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let parent = pending.parent().unwrap();
            fs::create_dir_all(parent)?;
            let mut file = tempfile::NamedTempFile::new_in(parent)?;
            file.write_all(head.as_bytes())?;
            file.persist_noclobber(&pending)?;
            head.clone()
        }
        Err(e) => return Err(e.into()),
    };
    if head != target {
        git(&["merge", "--ff-only", "--no-overwrite-ignore", &target])?;
    }
    println!("Building Arch…");
    let status = Command::new("cargo")
        .current_dir(&root)
        .args(["build", "--release", "--locked", "--target-dir", "target"])
        .status()?;
    if !status.success() {
        return fail("Build failed. Run arch update --retry after resolving the error.");
    }
    let status = Command::new(root.join("target/release/arch"))
        .current_dir(&root)
        .env("ARCH_REPO", &root)
        .env("ARCH_UPDATE_BASE", base)
        .args(["install", "--apply"])
        .status()?;
    if !status.success() {
        return fail("Installation failed. Run arch update --retry after resolving the error.");
    }
    fs::remove_file(pending)?;
    Ok(())
}
