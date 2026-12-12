use super::{Stats, storage};
use crate::common::{Result, home};
use crate::workflows::runtime::cache;
use std::{ffi::OsString, fs::File, io::Read, path::Path};

const NOTE: &str =
    "Only Arch-generated wallpaper video previews and the weather forecast cache are eligible.";

pub(super) fn cleanup(execute: bool) -> Result<Stats> {
    let mut stats = Stats::new(Some(0), Some(0), NOTE);
    let preview = cache()?.join("wallpaper-picker");
    visit(&preview, |dir| {
        for item in std::fs::read_dir(storage::fd_path(dir))? {
            let name = item?.file_name();
            if !name.to_str().is_some_and(|name| {
                name.strip_suffix(".png").is_some_and(|hash| {
                    hash.len() == 64
                        && hash
                            .bytes()
                            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
                })
            }) {
                continue;
            }
            let path = preview.join(&name);
            let result = handle(dir, name, execute, |file| {
                let mut signature = [0; 8];
                Ok(file.read_exact(&mut signature).is_ok() && signature == *b"\x89PNG\r\n\x1a\n")
            });
            record(&mut stats, path, result);
        }
        Ok(())
    })
    .unwrap_or_else(|_| {
        stats.error = Some("Could not safely access the wallpaper preview directory".into())
    });
    visit(&home()?.join(".cache"), |dir| {
        let name = OsString::from("open_meteo_cache.json");
        if std::fs::symlink_metadata(storage::fd_path(dir).join(&name))
            .is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound)
        {
            return Ok(());
        }
        record(
            &mut stats,
            home()?.join(".cache").join(&name),
            handle(dir, name, execute, |file| {
                let json: serde_json::Value =
                    serde_json::from_str(&storage::text(file, 8 * 1024 * 1024)?)?;
                Ok(json["forecast"]["current"].is_object()
                    && json["timestamp"].is_number()
                    && json["units"].is_string())
            }),
        );
        Ok(())
    })
    .unwrap_or_else(|_| {
        stats.error = Some("Could not safely access the weather cache directory".into())
    });
    Ok(stats)
}

fn visit(path: &Path, scan: impl FnOnce(&File) -> Result<()>) -> Result<()> {
    if let Some(dir) = storage::directory(path)? {
        scan(&dir)?;
    }
    Ok(())
}

fn handle(
    dir: &File,
    name: OsString,
    execute: bool,
    recognized: impl FnOnce(&mut File) -> Result<bool>,
) -> Result<Option<u64>> {
    let mut file = storage::regular_at(dir, &name)?;
    if !recognized(&mut file)? {
        return Ok(None);
    }
    if execute {
        Ok(Some(storage::remove(dir, &name, &file)?))
    } else {
        Ok(Some(storage::allocated(&file.metadata()?)))
    }
}

fn record(stats: &mut Stats, path: std::path::PathBuf, result: Result<Option<u64>>) {
    match result {
        Ok(Some(bytes)) => {
            stats.paths.push(path);
            *stats.entries.as_mut().unwrap() += 1;
            *stats.bytes.as_mut().unwrap() += bytes;
        }
        Ok(None) => {}
        Err(_) => {
            stats.error =
                Some("Skipped cache entries that could not be safely verified or removed".into())
        }
    }
}
