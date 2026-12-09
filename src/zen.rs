//! Zen Browser profile discovery, stylesheet symlinking, and `user.js` merging.
use crate::{
    common::{Result, check_parents, copy, exists, fail, is_link, mkdir},
    install::JournalEntry,
};
use std::{
    cmp::Reverse,
    collections::HashMap,
    fs, io,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    time::SystemTime,
};

pub const REPO_CHROME_CSS: &str = ".config/zen/chrome/userChrome.css";
pub const REPO_USER_JS: &str = ".config/zen/user.js";

const ZEN_PROFILE_ROOTS: &[&str] = &[".config/zen", ".zen", ".var/app/app.zen_browser.zen/.zen"];

const DISALLOWED_TOOLBOX_PREFS: &[&str] = &[
    "devtools.chrome.enabled",
    "devtools.debugger.remote-enabled",
    "devtools.debugger.prompt-connection",
];

#[derive(Debug, Clone)]
struct IniSection {
    name: String,
    values: HashMap<String, String>,
}

fn parse_ini(text: &str) -> Vec<IniSection> {
    let mut sections = Vec::new();
    let mut current: Option<IniSection> = None;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') && line.len() >= 2 {
            if let Some(section) = current.take() {
                sections.push(section);
            }
            current = Some(IniSection {
                name: line[1..line.len() - 1].trim().to_owned(),
                values: HashMap::new(),
            });
        } else if let Some((key, value)) = line.split_once('=')
            && let Some(section) = current.as_mut()
        {
            section
                .values
                .insert(key.trim().to_owned(), value.trim().to_owned());
        }
    }
    if let Some(section) = current {
        sections.push(section);
    }
    sections
}

fn resolve_profile_path(zen_root: &Path, raw_path: &str, is_relative: bool) -> PathBuf {
    let path = Path::new(raw_path);
    if is_relative || !path.is_absolute() {
        zen_root.join(path)
    } else {
        path.to_path_buf()
    }
}

fn modified_time(path: &Path) -> SystemTime {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

fn push_unique(candidates: &mut Vec<(PathBuf, bool)>, path: PathBuf, locked: bool) {
    if let Some(existing) = candidates.iter_mut().find(|(p, _)| *p == path) {
        existing.1 |= locked;
    } else {
        candidates.push((path, locked));
    }
}

/// Detect the active Zen Browser profile directory from `profiles.ini` or `installs.ini`.
pub fn detect_profile(target: &Path) -> Result<Option<PathBuf>> {
    for rel_root in ZEN_PROFILE_ROOTS {
        let zen_root = target.join(rel_root);
        if !zen_root.is_dir() || is_link(&zen_root) {
            continue;
        }
        let profiles_ini = zen_root.join("profiles.ini");
        let installs_ini = zen_root.join("installs.ini");
        if !profiles_ini.is_file() && !installs_ini.is_file() {
            continue;
        }

        let profile_sections = if profiles_ini.is_file() {
            parse_ini(&fs::read_to_string(&profiles_ini)?)
        } else {
            Vec::new()
        };
        let install_sections = if installs_ini.is_file() {
            parse_ini(&fs::read_to_string(&installs_ini)?)
        } else {
            Vec::new()
        };

        let mut profile_defs = Vec::new();
        let mut install_candidates = Vec::new();

        for section in &profile_sections {
            if section.name.starts_with("Profile") {
                if let Some(raw_path) = section.values.get("Path") {
                    let is_relative = section
                        .values
                        .get("IsRelative")
                        .is_none_or(|v| v != "0");
                    let is_default = section.values.get("Default").is_some_and(|v| v == "1");
                    let resolved = resolve_profile_path(&zen_root, raw_path, is_relative);
                    profile_defs.push((raw_path.as_str(), resolved, is_default));
                }
            } else if section.name.starts_with("Install")
                && let Some(default_path) = section.values.get("Default")
            {
                let locked = section.values.get("Locked").is_some_and(|v| v == "1");
                let resolved = profile_defs
                    .iter()
                    .find(|(raw, _, _)| *raw == default_path)
                    .map(|(_, path, _)| path.clone())
                    .unwrap_or_else(|| resolve_profile_path(&zen_root, default_path, true));
                push_unique(&mut install_candidates, resolved, locked);
            }
        }

        for section in &install_sections {
            if let Some(default_path) = section.values.get("Default") {
                let locked = section.values.get("Locked").is_some_and(|v| v == "1");
                let resolved = profile_defs
                    .iter()
                    .find(|(raw, _, _)| *raw == default_path)
                    .map(|(_, path, _)| path.clone())
                    .unwrap_or_else(|| resolve_profile_path(&zen_root, default_path, true));
                push_unique(&mut install_candidates, resolved, locked);
            }
        }

        let mut valid_installs: Vec<_> = install_candidates
            .into_iter()
            .filter(|(dir, _)| dir.is_dir() && !is_link(dir))
            .collect();
        if !valid_installs.is_empty() {
            valid_installs.sort_by_key(|(dir, locked)| {
                let prefs = dir.join("prefs.js");
                Reverse((*locked, prefs.is_file(), modified_time(&prefs)))
            });
            return Ok(Some(valid_installs.into_iter().next().unwrap().0));
        }

        let mut default_profiles: Vec<_> = profile_defs
            .iter()
            .filter(|(_, dir, is_default)| *is_default && dir.is_dir() && !is_link(dir))
            .map(|(_, dir, _)| dir.clone())
            .collect();
        if !default_profiles.is_empty() {
            default_profiles.sort_by_key(|dir| {
                let prefs = dir.join("prefs.js");
                Reverse((prefs.is_file(), modified_time(&prefs)))
            });
            return Ok(Some(default_profiles.into_iter().next().unwrap()));
        }

        let mut initialized_profiles: Vec<_> = profile_defs
            .iter()
            .filter(|(_, dir, _)| dir.is_dir() && !is_link(dir))
            .map(|(_, dir, _)| dir.clone())
            .collect();
        if !initialized_profiles.is_empty() {
            initialized_profiles.sort_by_key(|dir| {
                let prefs = dir.join("prefs.js");
                Reverse((prefs.is_file(), modified_time(&prefs)))
            });
            return Ok(Some(initialized_profiles.into_iter().next().unwrap()));
        }
    }
    Ok(None)
}

#[derive(Debug, Clone)]
struct PrefStmt {
    stmt_start: usize,
    stmt_end: usize,
    key: String,
    value: String,
    statement: String,
}

fn is_ident_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$'
}

fn skip_ws_and_comments(bytes: &[u8], mut i: usize) -> Result<usize> {
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
        } else if bytes.get(i..i + 2) == Some(b"//") {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if bytes.get(i..i + 2) == Some(b"/*") {
            i += 2;
            while i + 1 < bytes.len() && bytes.get(i..i + 2) != Some(b"*/") {
                i += 1;
            }
            if i + 1 >= bytes.len() {
                return fail("Unterminated block comment in user.js");
            }
            i += 2;
        } else {
            break;
        }
    }
    Ok(i)
}

fn parse_quoted_string(src: &str, start: usize) -> Result<(String, usize)> {
    let bytes = src.as_bytes();
    let quote = *bytes
        .get(start)
        .ok_or("Expected string literal in user_pref")?;
    if quote != b'"' && quote != b'\'' {
        return fail("Expected quoted preference key in user_pref");
    }
    let mut out = String::new();
    let mut i = start + 1;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            i += 1;
            if i >= bytes.len() {
                return fail("Unterminated escape in user_pref string");
            }
            let ch = src[i..].chars().next().unwrap();
            match ch {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                '\\' => out.push('\\'),
                '"' => out.push('"'),
                '\'' => out.push('\''),
                other => out.push(other),
            }
            i += ch.len_utf8();
        } else if b == quote {
            return Ok((out, i + 1));
        } else {
            let ch = src[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    fail("Unterminated string literal in user.js")
}

fn skip_string(bytes: &[u8], start: usize) -> Result<usize> {
    let quote = bytes[start];
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
        } else if bytes[i] == quote {
            return Ok(i + 1);
        } else {
            i += 1;
        }
    }
    fail("Unterminated string literal in user.js")
}

fn parse_user_prefs(src: &str) -> Result<Vec<PrefStmt>> {
    let bytes = src.as_bytes();
    let mut stmts = Vec::new();
    let mut i = 0;

    while i < bytes.len() {
        if bytes.get(i..i + 2) == Some(b"//") {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes.get(i..i + 2) == Some(b"/*") {
            i += 2;
            while i + 1 < bytes.len() && bytes.get(i..i + 2) != Some(b"*/") {
                i += 1;
            }
            if i + 1 >= bytes.len() {
                return fail("Unterminated block comment in user.js");
            }
            i += 2;
            continue;
        }
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            i = skip_string(bytes, i)?;
            continue;
        }
        if bytes[i..].starts_with(b"user_pref")
            && (i == 0 || !is_ident_char(bytes[i - 1]))
            && bytes
                .get(i + "user_pref".len())
                .is_some_and(|b| !is_ident_char(*b))
        {
            let stmt_start = i;
            let after_ident = skip_ws_and_comments(bytes, i + "user_pref".len())?;
            if bytes.get(after_ident) != Some(&b'(') {
                i = after_ident;
                continue;
            }
            let key_start = skip_ws_and_comments(bytes, after_ident + 1)?;
            let (key, after_key) = parse_quoted_string(src, key_start)?;
            let comma = skip_ws_and_comments(bytes, after_key)?;
            if bytes.get(comma) != Some(&b',') {
                return fail(format!("Malformed user_pref call for {key}"));
            }
            let val_start = skip_ws_and_comments(bytes, comma + 1)?;
            let mut j = val_start;
            let mut depth = 1usize;
            while j < bytes.len() {
                if bytes.get(j..j + 2) == Some(b"//") {
                    j += 2;
                    while j < bytes.len() && bytes[j] != b'\n' {
                        j += 1;
                    }
                } else if bytes.get(j..j + 2) == Some(b"/*") {
                    j += 2;
                    while j + 1 < bytes.len() && bytes.get(j..j + 2) != Some(b"*/") {
                        j += 1;
                    }
                    if j + 1 >= bytes.len() {
                        return fail("Unterminated block comment in user.js");
                    }
                    j += 2;
                } else if bytes[j] == b'"' || bytes[j] == b'\'' {
                    j = skip_string(bytes, j)?;
                } else if bytes[j] == b'(' {
                    depth += 1;
                    j += 1;
                } else if bytes[j] == b')' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    j += 1;
                } else {
                    j += 1;
                }
            }
            if depth != 0 {
                return fail(format!("Unclosed user_pref call for {key}"));
            }
            let value = src[val_start..j].trim().to_owned();
            let mut stmt_end = j + 1;
            while stmt_end < bytes.len() && matches!(bytes[stmt_end], b' ' | b'\t') {
                stmt_end += 1;
            }
            if bytes.get(stmt_end) == Some(&b';') {
                stmt_end += 1;
            } else {
                stmt_end = j + 1;
            }
            stmts.push(PrefStmt {
                stmt_start,
                stmt_end,
                key,
                value,
                statement: src[stmt_start..stmt_end].to_owned(),
            });
            i = stmt_end;
            continue;
        }
        i += src[i..].chars().next().map_or(1, char::len_utf8);
    }
    Ok(stmts)
}

fn remove_span_range(src: &str, start: usize, end: usize) -> (usize, usize) {
    let bytes = src.as_bytes();
    let line_start = src[..start].rfind('\n').map_or(0, |p| p + 1);
    let only_ws_before = src[line_start..start].bytes().all(|b| b == b' ' || b == b'\t');
    let mut after = end;
    while after < bytes.len() && matches!(bytes[after], b' ' | b'\t') {
        after += 1;
    }
    if only_ws_before && bytes.get(after) == Some(&b'\n') {
        (line_start, after + 1)
    } else if only_ws_before && after == bytes.len() && line_start > 0 {
        (line_start - 1, after)
    } else {
        (start, end)
    }
}

/// Merge managed `user_pref` entries into an existing `user.js` without duplicates.
pub fn merge_user_js(existing: &str, managed: &str) -> Result<String> {
    let managed_prefs = parse_user_prefs(managed)?;
    if managed_prefs.is_empty() {
        return fail("Repository Zen user.js defines no preferences");
    }
    if existing.trim().is_empty() {
        let mut out = managed.to_owned();
        if !out.ends_with('\n') {
            out.push('\n');
        }
        return Ok(out);
    }

    let existing_prefs = parse_user_prefs(existing)?;
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let mut additions: Vec<String> = Vec::new();

    for pref in &managed_prefs {
        let matches: Vec<_> = existing_prefs
            .iter()
            .filter(|e| e.key == pref.key)
            .collect();
        if let Some((first, duplicates)) = matches.split_first() {
            if first.value != pref.value {
                edits.push((first.stmt_start, first.stmt_end, pref.statement.clone()));
            }
            for dup in duplicates {
                let (rm_start, rm_end) = remove_span_range(existing, dup.stmt_start, dup.stmt_end);
                edits.push((rm_start, rm_end, String::new()));
            }
        } else {
            additions.push(pref.statement.clone());
        }
    }

    edits.sort_by_key(|(start, end, _)| (*start, *end));
    let mut out = String::with_capacity(existing.len() + managed.len());
    let mut cursor = 0;
    for (start, end, replacement) in edits {
        if start < cursor {
            continue;
        }
        out.push_str(&existing[cursor..start]);
        out.push_str(&replacement);
        cursor = end;
    }
    out.push_str(&existing[cursor..]);

    if !additions.is_empty() {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        for line in additions {
            out.push_str(&line);
            out.push('\n');
        }
    }
    Ok(out)
}

fn validate_css_braces(css: &str) -> Result<()> {
    let mut depth = 0i32;
    let bytes = css.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes.get(i..i + 2) == Some(b"/*") {
            i += 2;
            while i + 1 < bytes.len() && bytes.get(i..i + 2) != Some(b"*/") {
                i += 1;
            }
            if i + 1 >= bytes.len() {
                return fail("Unterminated CSS comment in userChrome.css");
            }
            i += 2;
            continue;
        }
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            i = skip_string(bytes, i)?;
            continue;
        }
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth < 0 {
                    return fail("Unexpected closing brace in userChrome.css");
                }
            }
            _ => {}
        }
        i += 1;
    }
    if depth != 0 {
        return fail("Unclosed brace in userChrome.css");
    }
    Ok(())
}

/// Validate the bundled Zen Browser customization files inside the repository.
pub fn validate(repo: &Path) -> Result<()> {
    let css_path = repo.join(REPO_CHROME_CSS);
    let user_js_path = repo.join(REPO_USER_JS);
    if !css_path.is_file() || is_link(&css_path) {
        return fail(format!("Missing Zen stylesheet: {}", css_path.display()));
    }
    if !user_js_path.is_file() || is_link(&user_js_path) {
        return fail(format!("Missing Zen user.js: {}", user_js_path.display()));
    }
    let css = fs::read_to_string(&css_path)?;
    if css.trim().is_empty() {
        return fail("Zen userChrome.css is empty");
    }
    validate_css_braces(&css)?;
    if !css.contains("--waybar-radius: 5px;") {
        return fail("Zen userChrome.css must match the 5px Waybar radius");
    }

    let user_js = fs::read_to_string(&user_js_path)?;
    let prefs = parse_user_prefs(&user_js)?;
    if !prefs
        .iter()
        .any(|p| p.key == "toolkit.legacyUserProfileCustomizations.stylesheets" && p.value == "true")
    {
        return fail(
            "Zen user.js must enable toolkit.legacyUserProfileCustomizations.stylesheets",
        );
    }
    for disallowed in DISALLOWED_TOOLBOX_PREFS {
        if prefs.iter().any(|p| p.key == *disallowed) {
            return fail(format!(
                "Zen user.js must not enable remote debugging preference {disallowed}"
            ));
        }
    }
    Ok(())
}

fn check_profile_parents(target: &Path, profile_dir: &Path, dest: &Path) -> Result<()> {
    if profile_dir.starts_with(target) {
        check_parents(target, dest)
    } else {
        if is_link(profile_dir) {
            return fail(format!(
                "Zen profile directory cannot be a symlink: {}",
                profile_dir.display()
            ));
        }
        check_parents(profile_dir, dest)
    }
}

fn read_existing_user_js(path: &Path) -> Result<String> {
    if is_link(path) {
        match fs::read_to_string(path) {
            Ok(text) => Ok(text),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            Err(err) => Err(err.into()),
        }
    } else if path.is_file() {
        Ok(fs::read_to_string(path)?)
    } else if exists(path) {
        fail(format!(
            "Expected file at Zen user.js path, found non-file: {}",
            path.display()
        ))
    } else {
        Ok(String::new())
    }
}

fn backup_target(
    target: &Path,
    backup: &Path,
    journal: &mut Vec<JournalEntry>,
    dest: &Path,
) -> Result<()> {
    let existed = exists(dest);
    if let Ok(rel) = dest.strip_prefix(target) {
        if existed {
            let saved = backup.join(rel);
            mkdir(saved.parent().unwrap())?;
            if is_link(dest) {
                symlink(fs::read_link(dest)?, &saved)?;
            } else {
                copy(dest, &saved)?;
            }
        }
        journal.push(JournalEntry {
            path: rel.to_str().ok_or("Non-UTF8 Zen path")?.to_owned(),
            existed,
        });
    } else if existed {
        let saved = backup
            .join("zen-external")
            .join(dest.file_name().ok_or("Missing Zen filename")?);
        mkdir(saved.parent().unwrap())?;
        if is_link(dest) {
            symlink(fs::read_link(dest)?, &saved)?;
        } else {
            copy(dest, &saved)?;
        }
    }
    Ok(())
}

fn write_atomic_user_js(dest: &Path, content: &str) -> Result<()> {
    let parent = dest.parent().ok_or("Missing user.js parent directory")?;
    let existing_mode = if exists(dest) && !is_link(dest) {
        Some(fs::metadata(dest)?.permissions().mode() & 0o777)
    } else {
        None
    };
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    io::Write::write_all(staged.as_file_mut(), content.as_bytes())?;
    staged
        .as_file()
        .set_permissions(fs::Permissions::from_mode(existing_mode.unwrap_or(0o644)))?;
    staged.as_file().sync_all()?;
    if is_link(dest) {
        fs::remove_file(dest)?;
    }
    staged.persist(dest)?;
    Ok(())
}

/// Preview Zen Browser customization without modifying files.
pub fn preview(repo: &Path, target: &Path) -> Result<()> {
    if !repo.join(REPO_USER_JS).is_file() || !repo.join(REPO_CHROME_CSS).is_file() {
        return Ok(());
    }
    let Some(profile_dir) = detect_profile(target)? else {
        println!(
            "Zen Browser: no initialized profile found under {}; skipping (launch Zen Browser once to initialize a profile).",
            target.display()
        );
        return Ok(());
    };
    let source_css = repo.join(REPO_CHROME_CSS).canonicalize()?;
    let dest_css = profile_dir.join("chrome/userChrome.css");
    let css_status = if is_link(&dest_css) && dest_css.canonicalize().is_ok_and(|p| p == source_css) {
        "already linked"
    } else {
        "would symlink"
    };
    let repo_user_js = fs::read_to_string(repo.join(REPO_USER_JS))?;
    let dest_user_js = profile_dir.join("user.js");
    let existing_user_js = read_existing_user_js(&dest_user_js)?;
    let merged_user_js = merge_user_js(&existing_user_js, &repo_user_js)?;
    let user_js_status =
        if !is_link(&dest_user_js) && dest_user_js.is_file() && merged_user_js == existing_user_js {
            "already configured"
        } else {
            "would merge"
        };
    println!(
        "Zen Browser profile: {}\n  userChrome.css: {} ({} -> {})\n  user.js: {} ({})",
        profile_dir.display(),
        css_status,
        dest_css.display(),
        source_css.display(),
        user_js_status,
        dest_user_js.display()
    );
    Ok(())
}

/// Apply Zen Browser stylesheet symlink and `user.js` merge to the active profile.
pub fn apply(
    repo: &Path,
    target: &Path,
    backup: &Path,
    journal: &mut Vec<JournalEntry>,
) -> Result<()> {
    if !repo.join(REPO_USER_JS).is_file() || !repo.join(REPO_CHROME_CSS).is_file() {
        return Ok(());
    }
    let Some(profile_dir) = detect_profile(target)? else {
        println!(
            "Zen Browser: no initialized profile found under {}; skipping (launch Zen Browser once and re-run to apply UI customizations).",
            target.display()
        );
        return Ok(());
    };

    let source_css = repo.join(REPO_CHROME_CSS).canonicalize()?;
    let chrome_dir = profile_dir.join("chrome");
    let dest_css = chrome_dir.join("userChrome.css");
    let dest_user_js = profile_dir.join("user.js");

    check_profile_parents(target, &profile_dir, &dest_css)?;
    check_profile_parents(target, &profile_dir, &dest_user_js)?;

    if exists(&dest_css) && dest_css.is_dir() && !is_link(&dest_css) {
        return fail(format!(
            "Expected file or symlink at {}, found directory",
            dest_css.display()
        ));
    }

    let repo_user_js = fs::read_to_string(repo.join(REPO_USER_JS))?;
    let existing_user_js = read_existing_user_js(&dest_user_js)?;
    let merged_user_js = merge_user_js(&existing_user_js, &repo_user_js)?;

    if is_link(&dest_css) && dest_css.canonicalize().is_ok_and(|p| p == source_css) {
        println!("Zen Browser: userChrome.css already linked ({})", dest_css.display());
    } else {
        mkdir(&chrome_dir)?;
        backup_target(target, backup, journal, &dest_css)?;
        if exists(&dest_css) {
            fs::remove_file(&dest_css)?;
        }
        symlink(&source_css, &dest_css)?;
        println!(
            "Zen Browser: linked {} -> {}",
            dest_css.display(),
            source_css.display()
        );
    }

    if !is_link(&dest_user_js) && dest_user_js.is_file() && merged_user_js == existing_user_js {
        println!("Zen Browser: user.js already configured ({})", dest_user_js.display());
    } else {
        backup_target(target, backup, journal, &dest_user_js)?;
        write_atomic_user_js(&dest_user_js, &merged_user_js)?;
        println!("Zen Browser: configured {}", dest_user_js.display());
    }

    Ok(())
}
