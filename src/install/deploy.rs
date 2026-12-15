//! Resolve the same destination and content for preview and apply. Never read
//! through a destination symlink or print the contents of local settings.
use super::{merge::Previous, *};
use sha2::{Digest, Sha256};

pub(super) const BASE: &str = ".local/state/arch/install-base";
const LEGACY_KITTY_CONFIG_SHA256: [u8; 32] = [
    0xc2, 0x44, 0xb2, 0x33, 0xc1, 0x08, 0xe1, 0x90, 0x45, 0x55, 0x2e, 0xfb, 0x61, 0xb8, 0x45, 0xc2,
    0x80, 0x00, 0x3b, 0xee, 0x0c, 0xf9, 0x25, 0xa4, 0xbc, 0x12, 0x99, 0xed, 0x7c, 0x47, 0xfb, 0x96,
];

pub(super) fn revision(repo: &Path) -> Option<String> {
    if !repo.join(".git").exists() {
        return None;
    }
    let out = Command::new("git")
        .current_dir(repo)
        .args(["rev-parse", "--verify", "HEAD"])
        .output()
        .ok()?;
    let id = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (out.status.success() && valid_revision(&id)).then_some(id)
}

fn valid_revision(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(super) fn previous(repo: &Path, target: &Path, has_revision: bool) -> Result<Previous> {
    let path = target.join(BASE);
    if is_link(&path) {
        return fail("Refusing a symlinked install base");
    }
    if !has_revision {
        return Ok(Previous::default());
    };
    let base = match fs::read_to_string(path) {
        Ok(id) if valid_revision(&id) => id,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Previous::default()),
        Err(e) => return Err(e.into()),
        _ => return fail("Invalid install base"),
    };
    // A shallow clone or a replaced checkout may no longer have the old tree.
    // No known ancestor means existing settings must be left alone.
    Ok(Previous::load(repo, &base).unwrap_or_else(|_| {
        eprintln!("Previous revision unavailable. Keeping differing local settings.");
        Previous::default()
    }))
}

pub(super) enum Change {
    Same,
    Keep,
    Link(PathBuf),
    Write(Vec<u8>, u32),
    Remove,
    Binary(PathBuf),
}

fn same_binary(dest: &Path, binary: &Path) -> Result<bool> {
    use std::{io::Read, os::unix::fs::MetadataExt};
    let mut left = fs::File::open(dest)?;
    let mut right = fs::File::open(binary)?;
    let (a, b) = (left.metadata()?, right.metadata()?);
    if a.ino() == b.ino() && a.dev() == b.dev() {
        return Ok(true);
    }
    let mut lhs = [0; 16384];
    let mut rhs = [0; 16384];
    loop {
        let n = left.read(&mut lhs)?;
        if n == 0 {
            return Ok(true);
        }
        right.read_exact(&mut rhs[..n])?;
        if lhs[..n] != rhs[..n] {
            return Ok(false);
        }
    }
}

impl Change {
    pub(super) fn binary(dest: &Path, binary: &Path) -> Result<Self> {
        if !is_link(dest)
            && dest.is_file()
            && mode(dest)? == mode(binary)?
            && fs::metadata(dest)?.len() == fs::metadata(binary)?.len()
            && same_binary(dest, binary)?
        {
            return Ok(Self::Same);
        }
        Ok(Self::Binary(binary.to_owned()))
    }

    pub(super) fn file(dest: &Path, bytes: &[u8], permissions: u32) -> Result<Self> {
        if !is_link(dest)
            && dest.is_file()
            && mode(dest)? == permissions
            && fs::metadata(dest)?.len() == bytes.len() as u64
            && fs::read(dest)? == bytes
        {
            return Ok(Self::Same);
        }
        Ok(Self::Write(bytes.to_vec(), permissions))
    }

    pub(super) fn apply(self, dest: &Path) -> Result<()> {
        match self {
            Self::Link(link) => {
                let staged = tempfile::tempdir_in(dest.parent().unwrap())?;
                let path = staged.path().join("link");
                symlink(link, &path)?;
                fs::rename(path, dest)?;
            }
            Self::Write(bytes, permissions) => {
                let mut staged = tempfile::NamedTempFile::new_in(dest.parent().unwrap())?;
                staged.write_all(&bytes)?;
                staged
                    .as_file()
                    .set_permissions(fs::Permissions::from_mode(permissions))?;
                staged.persist(dest)?;
            }
            Self::Binary(binary) => {
                let staged = tempfile::NamedTempFile::new_in(dest.parent().unwrap())?;
                copy(&binary, staged.path())?;
                staged.persist(dest)?;
            }
            Self::Remove => fs::remove_file(dest)?,
            Self::Same | Self::Keep => unreachable!(),
        }
        Ok(())
    }
}

pub(super) fn snapshot(
    repo: &Path,
    target: &Path,
    item: &Entry,
    portable: bool,
    previous: Option<&Previous>,
) -> Result<Change> {
    let src = repo.join(&item.path);
    let path = Path::new(&item.path);
    let relative_dest = installation_path(path);
    let dest = target.join(&relative_dest);
    let monitor = portable && item.path == ".config/hypr/user_configs/monitors.lua";
    let protect = previous.is_some()
        && path.starts_with(".config")
        && !path.starts_with(".config/arch/fonts")
        && !monitor;
    if item.link.is_some() {
        let resolved = src.canonicalize()?;
        let link_destination = installation_path(resolved.strip_prefix(repo.canonicalize()?)?);
        let link = relative(relative_dest.parent().unwrap(), &link_destination);
        if fs::read_link(&dest).ok().as_ref() == Some(&link) {
            return Ok(Change::Same);
        }
        if protect && exists(&dest) {
            return Ok(Change::Keep);
        }
        return Ok(Change::Link(link));
    }
    if protect && is_link(&dest) {
        return Ok(Change::Keep);
    }
    let mut data = fs::read(src)?;
    if monitor {
        data=b"-- Portable monitor fallback; saved configuration remains in the repository.\nhl.monitor({ output = \"\", mode = \"preferred\", position = \"auto\", scale = \"1\" })\n".to_vec();
    } else if !path.starts_with("assets/wallpapers")
        && let Ok(text) = std::str::from_utf8(&data)
        && text.contains("@@DOTFILES_HOME@@")
    {
        data = text
            .replace(
                "@@DOTFILES_HOME@@",
                target.to_str().ok_or("Non-UTF8 target home")?,
            )
            .into_bytes();
    }
    let permissions = item.mode.unwrap();
    if !is_link(&dest) && dest.is_file() {
        let local = fs::read(&dest)?;
        if data == local {
            if mode(&dest)? == permissions {
                return Ok(Change::Same);
            }
            if protect {
                return Ok(Change::Keep);
            }
        } else if protect && let Some(previous) = previous {
            // The restored Kitty config can predate the recorded install base.
            // Replace the known copy while preserving any user-edited version.
            if item.path == ".config/kitty/kitty.conf"
                && Sha256::digest(&local)[..] == LEGACY_KITTY_CONFIG_SHA256
            {
                return Ok(Change::Write(data, mode(&dest)?));
            }
            data = match item.path.as_str() {
                thunar::ACTIONS_PATH => thunar::merge_actions(&local, &data)?,
                thunar::HELPERS_PATH => thunar::merge_helpers(&local, &data)?,
                _ => previous.merge(repo, target, &item.path, &local, data)?,
            };
            if data == local {
                return Ok(Change::Keep);
            }
            // Merging text must not widen the permissions of a private file.
            return Ok(Change::Write(data, mode(&dest)?));
        }
    }
    Ok(Change::Write(data, permissions))
}
