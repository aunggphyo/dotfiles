use crate::common::{Result, fail};
use serde_json::Value;
use std::{collections::HashMap, fs, path::Path, process::Command};

pub(super) struct Previous(HashMap<String, String>);

impl Previous {
    pub(super) fn load(repo: &Path, base: &str) -> Result<Self> {
        let tree = Command::new("git")
            .current_dir(repo)
            .args(["ls-tree", "-rz", "--end-of-options", base, "--", ".config"])
            .output()?;
        if !tree.status.success() {
            return fail(String::from_utf8_lossy(&tree.stderr));
        }
        let mut blobs = HashMap::new();
        for entry in String::from_utf8(tree.stdout)?.split_terminator('\0') {
            let (metadata, path) = entry.split_once('\t').ok_or("Invalid Git tree entry")?;
            if metadata.starts_with("100") {
                blobs.insert(
                    path.to_owned(),
                    metadata.split_whitespace().last().unwrap().to_owned(),
                );
            }
        }
        Ok(Self(blobs))
    }

    pub(super) fn merge(
        &self,
        repo: &Path,
        home: &Path,
        path: &str,
        saved: &Path,
        incoming: Vec<u8>,
    ) -> Result<Vec<u8>> {
        let Ok(new) = std::str::from_utf8(&incoming) else {
            return Ok(incoming);
        };
        if new.contains('\0') {
            return Ok(incoming);
        }
        let local = fs::read(saved)?;
        if local == incoming {
            return Ok(incoming);
        }
        let Some(blob) = self.0.get(path) else {
            println!("Keeping existing local file without a common base: {path}");
            return Ok(local);
        };
        let old = Command::new("git")
            .current_dir(repo)
            .args(["cat-file", "blob", blob])
            .output()?;
        if !old.status.success() {
            return fail(String::from_utf8_lossy(&old.stderr));
        }
        let base = String::from_utf8(old.stdout)?
            .replace("@@DOTFILES_HOME@@", home.to_str().ok_or("Non-UTF8 home")?);
        if base.as_bytes() == local {
            return Ok(incoming);
        }
        if base == new {
            return Ok(local);
        }
        println!("Merging local edits: {path}");
        if path.ends_with(".json")
            && let (Ok(base), Ok(local), Ok(new)) = (
                serde_json::from_str(&base),
                serde_json::from_slice(&local),
                serde_json::from_str(new),
            )
        {
            let merged = merge_json(&base, &local, &new);
            let mut bytes = serde_json::to_vec_pretty(&merged)?;
            bytes.push(b'\n');
            return Ok(bytes);
        }
        merge_text(&base, std::str::from_utf8(&local)?, new)
    }
}

fn merge_json(base: &Value, local: &Value, new: &Value) -> Value {
    if local == base {
        return new.clone();
    }
    let (Some(old), Some(mut result), Some(next)) = (
        base.as_object(),
        local.as_object().cloned(),
        new.as_object(),
    ) else {
        return local.clone();
    };
    for (key, value) in old {
        if !next.contains_key(key) && result.get(key) == Some(value) {
            result.shift_remove(key);
        }
    }
    for (key, value) in next {
        match (old.get(key), result.get(key)) {
            (None, None) => {
                result.insert(key.clone(), value.clone());
            }
            (Some(before), Some(current)) => {
                result.insert(key.clone(), merge_json(before, current, value));
            }
            _ => {}
        }
    }
    Value::Object(result)
}

fn assignment(line: &str) -> Option<&str> {
    let (key, _) = line.trim().split_once('=')?;
    let key = key.trim();
    (!key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b)))
    .then_some(key)
}

fn merge_text(base: &str, local: &str, new: &str) -> Result<Vec<u8>> {
    // Resolve aligned assignments first so adjacent edits don't form one Git conflict.
    let mut old: Vec<_> = base.split_inclusive('\n').collect();
    let mut next: Vec<_> = new.split_inclusive('\n').collect();
    for ((before, after), current) in old
        .iter_mut()
        .zip(&mut next)
        .zip(local.split_inclusive('\n'))
    {
        if current != *before
            && let Some(key) = assignment(before)
            && assignment(current) == Some(key)
            && assignment(after) == Some(key)
        {
            *before = current;
            *after = current;
        }
    }
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("base"), old.concat())?;
    fs::write(dir.path().join("local"), local)?;
    fs::write(dir.path().join("new"), next.concat())?;
    let output = Command::new("git")
        .current_dir(dir.path())
        .args(["merge-file", "-p", "--ours", "local", "base", "new"])
        .output()?;
    if !output.status.success() {
        return fail(String::from_utf8_lossy(&output.stderr));
    }
    Ok(output.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn monitor_scale_wins_while_adjacent_defaults_update() {
        let base = "position = \"auto\",\nscale = \"1\",\n";
        let local = "position = \"auto\",\nscale = \"1.5\",\n";
        let new = "position = \"0x0\",\nscale = \"2\",\ntransform = 0,\n";
        assert_eq!(
            merge_text(base, local, new).unwrap(),
            b"position = \"0x0\",\nscale = \"1.5\",\ntransform = 0,\n"
        );
    }

    #[test]
    fn nested_settings_preserve_local_changes_and_deletions() {
        let base = json!({"display":{"scale":1,"mode":"auto"},"removed":true,"hidden":1});
        let local = json!({"display":{"scale":1.5,"mode":"auto"},"removed":true,"custom":1});
        let new = json!({"display":{"scale":2,"mode":"preferred"},"hidden":2,"added":true});
        assert_eq!(
            merge_json(&base, &local, &new),
            json!({"display":{"scale":1.5,"mode":"preferred"},"custom":1,"added":true})
        );
    }

    #[test]
    fn reads_previous_commit_without_modifying_backup_or_checkout() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let repo = dir.path();
        let path = ".config/test.conf";
        fs::create_dir(repo.join(".config"))?;
        fs::write(repo.join(path), "home=@@DOTFILES_HOME@@\nscale=1\n")?;
        for args in [
            vec!["init", "-q"],
            vec!["add", path],
            vec![
                "-c",
                "user.name=test",
                "-c",
                "user.email=test@example.org",
                "commit",
                "-qm",
                "base",
            ],
        ] {
            assert!(
                Command::new("git")
                    .current_dir(repo)
                    .args(args)
                    .status()?
                    .success()
            );
        }
        let previous = Previous::load(repo, "HEAD")?;
        let local = format!("home={}\nscale=2\n", repo.display());
        let saved = repo.join("backup");
        fs::write(&saved, &local)?;
        let new = "home=/new\nscale=1\n";
        fs::write(repo.join(path), new)?;
        assert_eq!(
            previous.merge(repo, repo, path, &saved, new.into())?,
            b"home=/new\nscale=2\n"
        );
        assert_eq!(fs::read_to_string(saved)?, local);
        assert_eq!(fs::read_to_string(repo.join(path))?, new);
        Ok(())
    }
}
