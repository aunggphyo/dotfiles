pub(crate) mod bus;
pub(crate) mod font_weight;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    error::Error,
    fs,
    io::{self, Write},
    os::unix::fs::PermissionsExt,
    path::{Component, Path, PathBuf},
};
pub type Result<T> = std::result::Result<T, Box<dyn Error>>;
/// Align tab-separated command labels and descriptions after nesting the help tree.
pub(crate) fn align_help(text: &str) -> String {
    let width = text
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(label, _)| label.chars().count())
        .max()
        .unwrap_or(0)
        + 2;
    text.lines()
        .map(|line| match line.split_once('\t') {
            Some((label, description)) => format!("{label:width$}{description}"),
            None => line.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}
pub fn fail<T>(message: impl Into<String>) -> Result<T> {
    Err(message.into().into())
}
pub fn repo() -> PathBuf {
    std::env::var_os("ARCH_REPO")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            // Keep development builds and tests tied to their own checkout.
            let home = home().ok()?;
            if std::env::current_exe().ok()? != home.join(crate::desktop::INSTALL_PATH) {
                return None;
            }
            let root = home.join("dotfiles").canonicalize().ok()?;
            ["Cargo.toml", "Cargo.lock", "src/main.rs", "snapshot.json"]
                .iter()
                .all(|file| root.join(file).is_file())
                .then_some(root)
        })
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
}
pub fn home() -> Result<PathBuf> {
    Ok(PathBuf::from(std::env::var("HOME")?))
}
pub fn exists(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}
pub fn is_link(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
}
pub fn mkdir(p: &Path) -> Result<()> {
    fs::create_dir_all(p)?;
    Ok(())
}
pub fn hash(p: &Path) -> Result<String> {
    Ok(Sha256::digest(fs::read(p)?)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}
pub fn copy(source: &Path, dest: &Path) -> Result<()> {
    fs::copy(source, dest)?;
    fs::set_permissions(dest, fs::metadata(source)?.permissions())?;
    Ok(())
}
pub fn write_json<T: Serialize>(p: &Path, value: &T) -> Result<()> {
    fs::write(p, serde_json::to_string_pretty(value)? + "\n")?;
    Ok(())
}
pub fn read_json<T: serde::de::DeserializeOwned>(p: &Path) -> Result<T> {
    Ok(serde_json::from_slice(&fs::read(p)?)?)
}
pub fn mode(p: &Path) -> Result<u32> {
    Ok(fs::metadata(p)?.permissions().mode() & 0o777)
}
pub fn valid_path(p: &str) -> Result<()> {
    if p.is_empty()
        || p.split('/').any(|s| s.is_empty() || s == "." || s == "..")
        || Path::new(p).is_absolute()
    {
        return fail(format!("Unsafe manifest path: {p}"));
    }
    Ok(())
}
pub fn check_parents(base: &Path, dest: &Path) -> Result<()> {
    if !dest.starts_with(base) || dest == base {
        return fail(format!("Unsafe destination: {}", dest.display()));
    }
    for parent in dest.parent().unwrap().ancestors() {
        match fs::symlink_metadata(parent) {
            Ok(m) if m.file_type().is_symlink() || !m.is_dir() => {
                return fail(format!(
                    "Cannot write through non-directory or symlink: {}",
                    parent.display()
                ));
            }
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
            _ => (),
        }
        if parent == base {
            break;
        }
    }
    Ok(())
}
pub fn absolute(p: &str) -> Result<PathBuf> {
    let p = if p == "~" {
        home()?
    } else if let Some(s) = p.strip_prefix("~/") {
        home()?.join(s)
    } else {
        PathBuf::from(p)
    };
    let p = if p.is_absolute() {
        p
    } else {
        std::env::current_dir()?.join(p)
    };
    let mut clean = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                clean.pop();
            }
            Component::CurDir => (),
            _ => clean.push(c),
        }
    }
    if clean.exists() {
        Ok(clean.canonicalize()?)
    } else {
        Ok(clean)
    }
}
pub fn walk(root: &Path) -> Result<Vec<PathBuf>> {
    let mut files = vec![];
    if !root.exists() {
        return Ok(files);
    }
    for e in fs::read_dir(root)? {
        let e = e?;
        if e.file_type()?.is_dir() {
            files.extend(walk(&e.path())?);
        } else {
            files.push(e.path());
        }
    }
    files.sort();
    Ok(files)
}
pub fn relative(base: &Path, target: &Path) -> PathBuf {
    let a: Vec<_> = base.components().collect();
    let b: Vec<_> = target.components().collect();
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut result = PathBuf::new();
    for _ in common..a.len() {
        result.push("..");
    }
    for c in &b[common..] {
        result.push(c);
    }
    result
}

// Read compatibility until the next applied install migrates the old directory.
pub fn notification_file(config: &Path, name: &str) -> PathBuf {
    let current = config.join("arch/notifications").join(name);
    let legacy = config.join("nox/notifications").join(name);
    if !current.exists() && legacy.is_file() {
        legacy
    } else {
        current
    }
}

// Only these application assets belong in a desktop snapshot. Never scan ~/.local.
pub(crate) const DESKTOP_FILES: [(&str, &str); 3] = [
    (
        "assets/desktop/ghostty.desktop",
        ".local/share/xfce4/helpers/ghostty.desktop",
    ),
    (
        "assets/desktop/io.github.arch.SshManager.desktop",
        ".local/share/applications/io.github.arch.SshManager.desktop",
    ),
    (
        "assets/desktop/io.github.arch.SshManager.svg",
        ".local/share/icons/hicolor/scalable/apps/io.github.arch.SshManager.svg",
    ),
];

pub fn repository_path(home_relative: &Path) -> PathBuf {
    for (source, destination) in DESKTOP_FILES {
        if home_relative == Path::new(destination) {
            return PathBuf::from(source);
        }
    }
    let path = if home_relative == Path::new(".zshrc") {
        PathBuf::from(".config/zsh/.zshrc")
    } else if home_relative == Path::new(".local/share/fonts/ArchLucide.ttf") {
        PathBuf::from(".config/arch/fonts/archlucide.ttf")
    } else if let Ok(rest) = home_relative.strip_prefix(".config/hypr/waybar") {
        Path::new(".config/waybar").join(rest)
    } else if let Ok(rest) = home_relative.strip_prefix(".config/quickshell/waybar_calendar") {
        Path::new(".config/waybar/calendar").join(rest)
    } else if let Ok(rest) = home_relative.strip_prefix(".config/nox/notifications") {
        Path::new(".config/arch/notifications").join(rest)
    } else if let Ok(rest) = home_relative.strip_prefix(".config/arch/icons") {
        Path::new("assets/icons").join(rest)
    } else if let Ok(rest) = home_relative.strip_prefix(".local/share/fonts") {
        Path::new(".config/arch/fonts").join(rest)
    } else if let Ok(rest) = home_relative.strip_prefix(".config/hypr/lock-assets") {
        Path::new("assets/hyprlock").join(rest)
    } else if let Ok(rest) = home_relative.strip_prefix("Pictures/wallpapers") {
        Path::new("assets/wallpapers").join(rest)
    } else if let Ok(rest) = home_relative.strip_prefix("Pictures") {
        Path::new("assets/wallpapers").join(rest)
    } else {
        home_relative.to_owned()
    };
    match path.file_name().and_then(|name| name.to_str()) {
        Some("README.md") if path == Path::new(".config/mpv/README.md") => {
            path.with_file_name("readme.md")
        }
        Some("Lucide.js")
            if path.starts_with(".config/quickshell")
                || path.starts_with(".config/waybar/calendar") =>
        {
            path.with_file_name("lucide.js")
        }
        Some("LucidePaths.js") if path.starts_with(".config/sddm/theme/components") => {
            path.with_file_name("lucidepaths.js")
        }
        _ => path,
    }
}

pub fn installation_path(repo_relative: &Path) -> PathBuf {
    for (source, destination) in DESKTOP_FILES {
        if repo_relative == Path::new(source) {
            return PathBuf::from(destination);
        }
    }
    if repo_relative == Path::new(".config/zsh/.zshrc") {
        PathBuf::from(".zshrc")
    } else if repo_relative == Path::new(".config/arch/fonts/archlucide.ttf") {
        PathBuf::from(".local/share/fonts/ArchLucide.ttf")
    } else if let Ok(rest) = repo_relative.strip_prefix("assets/icons") {
        Path::new(".config/arch/icons").join(rest)
    } else if let Ok(rest) = repo_relative.strip_prefix(".config/arch/fonts") {
        Path::new(".local/share/fonts").join(rest)
    } else if let Ok(rest) = repo_relative.strip_prefix("assets/hyprlock") {
        Path::new(".config/hypr/lock-assets").join(rest)
    } else if let Ok(rest) = repo_relative.strip_prefix("assets/wallpapers") {
        Path::new("Pictures/wallpapers").join(rest)
    } else {
        repo_relative.to_owned()
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<u32>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub files: Vec<Entry>,
}
impl Entry {
    pub fn from_file(root: &Path, p: &Path) -> Result<Self> {
        let name = p
            .strip_prefix(root)?
            .to_str()
            .ok_or("Non-UTF8 filename")?
            .to_owned();
        Ok(if is_link(p) {
            Self {
                path: name,
                link: Some(
                    fs::read_link(p)?
                        .to_str()
                        .ok_or("Non-UTF8 symlink")?
                        .to_owned(),
                ),
                sha256: None,
                mode: None,
            }
        } else {
            Self {
                path: name,
                link: None,
                sha256: Some(hash(p)?),
                mode: Some(mode(p)?),
            }
        })
    }
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    if let Ok(meta) = fs::metadata(path) {
        file.as_file().set_permissions(meta.permissions())?;
    }
    file.write_all(bytes)?;
    file.persist(path)?;
    Ok(())
}

pub(crate) fn escape_markup(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
