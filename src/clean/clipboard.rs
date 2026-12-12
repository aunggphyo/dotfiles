use super::{Options, Stats, storage};
use crate::common::{Result, fail, home};
use crate::workflows::runtime::{cache, env_path};
use std::{
    fs::File,
    io::{Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
};

fn cliphist(command: &str, file: &File) -> Command {
    let mut process = Command::new("cliphist");
    process
        .args(["-config-path", "/dev/null", "-db-path"])
        .arg(storage::fd_path(file))
        .arg(command)
        .stderr(Stdio::null());
    process
}

fn rows(file: &File) -> Result<Vec<u64>> {
    let result = cliphist("list", file).output()?;
    if !result.status.success() {
        return fail("Cliphist could not list its database");
    }
    result
        .stdout
        .split(|&b| b == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| {
            let id = line.split(|&b| b == b'\t').next().unwrap_or_default();
            Ok(std::str::from_utf8(id)?.parse()?)
        })
        .collect()
}

pub(super) fn history(options: &Options, execute: bool) -> Result<Stats> {
    let version = Command::new("cliphist")
        .arg("version")
        .output()
        .map_err(|_| "Cliphist is unavailable")?;
    if !version.status.success() {
        return fail("Could not discover the Cliphist database");
    }
    let mut lines = [&version.stdout, &version.stderr]
        .into_iter()
        .filter_map(|output| std::str::from_utf8(output).ok())
        .flat_map(str::lines);
    // A newer schema may attach protections to the entries returned by list.
    if !lines.clone().any(|line| line == "version\t0.7.0") {
        return fail("Cliphist version is unverified for cleanup");
    }
    let path = lines
        .find_map(|line| line.strip_prefix("db-path\t"))
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .ok_or("Cliphist did not report its configured database path")?;
    let state = env_path("XDG_STATE_HOME").unwrap_or(home()?.join(".local/state"));
    if ![cache()?, state]
        .iter()
        .any(|root| path.starts_with(root.join("cliphist")))
    {
        return fail("Cliphist database is outside its approved XDG cache or state directory");
    }
    let note = if options.clear_clipboard {
        "Cliphist has no pin records. The active clipboard and primary selection are included."
    } else {
        "Cliphist has no pin records. Active clipboard and primary selection stay in place."
    };
    let Some(mut file) = storage::regular(&path, false)? else {
        return selection(options, execute, Stats::empty(note));
    };
    let mut header = [0; 20];
    if file.read_exact(&mut header).is_err() || header[16..20] != [0xed, 0xda, 0x0c, 0xed] {
        return fail("Configured clipboard store is not a verified Bolt database");
    }
    let entries = rows(&file)?;
    if !execute || entries.is_empty() {
        return selection(
            options,
            execute,
            Stats::new(Some(entries.len()), None, note).at(path),
        );
    }
    let before = storage::allocated(&file.metadata()?);
    // The installed Cliphist supports batch deletion in one Bolt transaction.
    // Passing verified IDs leaves the database inode intact for active writers.
    let mut child = cliphist("delete", &file)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    let sent = (|| -> std::io::Result<()> {
        let mut input = child.stdin.take().unwrap();
        for id in &entries {
            writeln!(input, "{id}\t")?;
        }
        Ok(())
    })();
    let status = child.wait()?;
    sent?;
    if !status.success() {
        return fail("Cliphist rejected the deletion transaction");
    }
    let after = match rows(&file) {
        Ok(after) => after.into_iter().collect::<std::collections::HashSet<_>>(),
        Err(_) => {
            let mut stats = Stats::new(None, None, note);
            stats.error = Some(
                "Cliphist committed the deletion, but the remaining count could not be verified"
                    .into(),
            );
            return selection(options, execute, stats);
        }
    };
    let removed = entries.iter().filter(|id| !after.contains(id)).count();
    let actual = before.saturating_sub(storage::allocated(&file.metadata()?));
    selection(
        options,
        execute,
        Stats::new(Some(removed), Some(actual), note),
    )
}

fn selection(options: &Options, execute: bool, mut stats: Stats) -> Result<Stats> {
    if options.clear_clipboard && execute {
        for args in [&["--clear"][..], &["--primary", "--clear"][..]] {
            if !Command::new("wl-copy")
                .args(args)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
            {
                stats.error = Some("Could not clear both active selections".into());
            }
        }
    }
    Ok(stats)
}
