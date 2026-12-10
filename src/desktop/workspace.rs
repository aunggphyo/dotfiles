// SPDX-License-Identifier: GPL-3.0-or-later
// Based on persistworkspacelayout.sh by KoolDots / LinuxBeginnings.
use crate::common::{Result, fail};
use regex_lite::Regex;
use std::{fs, io, path::Path};

const HEADER: &str = "-- User workspace rules for Lua workflow.\n\
    -- persistworkspacelayout.sh writes workspace layout rules into this file.\n\
    -- Keep custom hl.workspace_rule(...) entries here so upgrades preserve them.\n\n";

pub fn update(path: &Path, workspace: &str, monitor: &str, layout: &str) -> Result<()> {
    let (workspace, monitor, layout) = (workspace.trim(), monitor.trim(), layout.trim());
    if workspace.is_empty()
        || monitor.is_empty()
        || !matches!(layout, "master" | "dwindle" | "scrolling" | "monocle")
    {
        return fail("Invalid workspace, monitor, or layout");
    }
    // Preserve a symlink used to store workspace settings elsewhere.
    let path = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_symlink() => path.canonicalize()?,
        _ => path.to_owned(),
    };
    let mut content = match fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error.into()),
    };
    if content.trim().is_empty() {
        content = HEADER.to_owned();
    }
    // Match rule tables while allowing braces and escaped quotes inside strings.
    let rule = Regex::new(
        r#"hl\.workspace_rule\(\s*\{((?:[^}"']|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*')*)\}\s*\)"#,
    )?;
    let fields =
        Regex::new(r#"([a-zA-Z_]\w*)\s*=\s*("(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|[^\s,]+)"#)?;
    let mut result = String::new();
    let mut offset = 0;
    let mut updated = false;
    for captures in rule.captures_iter(&content) {
        let body = captures.get(1).unwrap();
        let params: std::collections::HashMap<_, _> = fields
            .captures_iter(body.as_str())
            .map(|field| (field.get(1).unwrap().as_str(), field.get(2).unwrap()))
            .collect();
        let matches = |key, expected: &str| {
            params.get(key).is_some_and(|value| {
                let value = value.as_str();
                value.trim_matches(['"', '\'']) == expected || value == lua_string(expected)
            })
        };
        if !matches("workspace", workspace) || !matches("monitor", monitor) {
            continue;
        }
        updated = true;
        if let Some(value) = params.get("layout") {
            result.push_str(&content[offset..body.start() + value.start()]);
            result.push_str(&lua_string(layout));
            offset = body.start() + value.end();
        } else {
            let trimmed = body.as_str().trim_end();
            let end = body.start() + trimmed.len();
            result.push_str(&content[offset..end]);
            if !trimmed.ends_with(',') {
                result.push(',');
            }
            result.push_str(&format!(" layout = {}", lua_string(layout)));
            offset = end;
        }
    }
    result.push_str(&content[offset..]);
    if !updated {
        if !result.ends_with('\n') {
            result.push('\n');
        }
        result.push_str(&format!(
            "hl.workspace_rule({{ workspace = {}, monitor = {}, layout = {} }})\n",
            lua_string(workspace),
            lua_string(monitor),
            lua_string(layout)
        ));
    }
    crate::common::write_atomic(&path, result.as_bytes())
}

fn lua_string(value: &str) -> String {
    let mut escaped = String::from("\"");
    for ch in value.chars() {
        match ch {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            ch if ch.is_ascii_control() => escaped.push_str(&format!("\\{:03}", ch as u8)),
            _ => escaped.push(ch),
        }
    }
    escaped.push('"');
    escaped
}
