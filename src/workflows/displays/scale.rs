//! Edit literal monitor rules without executing user Lua or rewriting other outputs.
use super::{Result, fail, lua, monitor_lua_path};
use std::{fs, io::ErrorKind, path::PathBuf};

pub(super) fn prepare(
    port: &str,
    change: super::MonitorChange,
) -> Result<Option<(PathBuf, String)>> {
    if port.is_empty() {
        return fail("Focused monitor did not report an output name");
    }
    let path = monitor_lua_path()?;
    let parent = path.parent().ok_or("Missing monitor config directory")?;
    if path.is_symlink() {
        return fail("Refusing to replace a symlinked monitors.lua");
    }
    // A linked config directory may point straight into the checkout.
    let existing = parent
        .ancestors()
        .find(|p| p.exists())
        .ok_or("Missing config root")?;
    if let Ok(repo) = crate::common::repo().canonicalize()
        && existing.canonicalize()?.starts_with(repo)
    {
        return fail("Refusing to edit a monitor config inside the dotfiles checkout");
    }
    let original = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let updated = edit_rule(&original, port, change)?;
    Ok((updated != original).then_some((path, updated)))
}

#[cfg(test)]
fn edit(source: &str, port: &str, scale: f64) -> Result<String> {
    edit_rule(source, port, super::MonitorChange::Scale(scale))
}

fn edit_rule(source: &str, port: &str, change: super::MonitorChange) -> Result<String> {
    let (key, replacement) = change.field();
    // Keep byte offsets so comments, quotes, indentation and line endings survive.
    let lexer = regex_lite::Regex::new(
        r#"(?s)--\[=*\[|--[^\n]*|\[=*\[|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|[a-zA-Z_][a-zA-Z_0-9]*|[0-9]+(?:\.[0-9]+)?|\S"#,
    )?;
    let mut tokens = Vec::new();
    let mut offset = 0;
    while let Some(token) = lexer.find_at(source, offset) {
        offset = token.end();
        let text = token.as_str();
        let bracket = text.strip_prefix("--").unwrap_or(text);
        if bracket.starts_with('[')
            && bracket.ends_with('[')
            && bracket.len() > 1
            && bracket[1..bracket.len() - 1].bytes().all(|b| b == b'=')
        {
            let end = bracket.replace('[', "]");
            offset += source[offset..].find(&end).ok_or("Unclosed Lua block")? + end.len();
        } else if !text.starts_with("--") {
            tokens.push(token);
        }
    }

    let mut result = source.to_owned();
    // The last matching output rule takes precedence.
    for (i, token) in tokens.iter().enumerate().rev() {
        if token.as_str() != "hl" {
            continue;
        }
        let mut fields = &tokens[i + 1..];
        if !fields
            .iter()
            .take(2)
            .map(|t| t.as_str())
            .eq([".", "monitor"])
        {
            continue;
        }
        fields = &fields[2..];
        if fields.first().is_some_and(|t| t.as_str() == "(") {
            fields = &fields[1..];
        }
        if fields.first().is_none_or(|t| t.as_str() != "{") {
            continue;
        }
        let start = fields[0].end();
        let end = fields
            .iter()
            .position(|t| t.as_str() == "}")
            .ok_or("Unclosed monitor rule")?;
        let fields = &fields[1..end];
        if fields.iter().any(|t| t.as_str() == "{") {
            return fail("Cannot safely edit a nested monitor rule");
        }
        let field = |name: &str| {
            fields
                .split(|t| matches!(t.as_str(), "," | ";"))
                .filter(|f| f.len() >= 2 && f[0].as_str() == name && f[1].as_str() == "=")
                .next_back()
        };
        let Some(output) = field("output") else {
            continue;
        };
        if output.len() != 3
            || !(output[2].as_str() == lua(port) || output[2].as_str() == format!("'{port}'"))
        {
            continue;
        }
        if let Some(value) = field(key) {
            if value.len() != 3 {
                return fail(format!("Cannot overwrite a computed monitor {key}"));
            }
            let literal = value[2];
            let quoted = literal.as_str().starts_with(['"', '\'']);
            if matches!(change, super::MonitorChange::Scale(_)) {
                if !quoted && literal.as_str().parse::<f64>().is_err() {
                    return fail("Cannot overwrite a computed monitor scale");
                }
                let pad = usize::from(quoted);
                result.replace_range(literal.start() + pad..literal.end() - pad, &replacement);
            } else if quoted {
                result.replace_range(literal.range(), &replacement);
            } else {
                return fail("Cannot overwrite a computed monitor mode");
            }
        } else {
            result.insert_str(start, &format!(" {key} = {replacement},"));
        }
        return Ok(result);
    }
    if !result.is_empty() && !result.ends_with('\n') {
        result.push('\n');
    }
    result.push_str(&format!(
        "hl.monitor({{ output = {}, {key} = {replacement} }})\n",
        lua(port)
    ));
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_changes_the_active_output_literal() {
        let text = include_str!("../../../.config/hypr/user_configs/monitors.lua");
        let updated = edit(text, "eDP-1", 1.2).unwrap();
        assert_eq!(
            updated,
            text.replace("\n     scale = \"1\"", "\n     scale = \"1.2\"")
        );
        assert_ne!(text, updated);
        assert_eq!(edit(&updated, "eDP-1", 1.2).unwrap(), updated);
    }

    #[test]
    fn preserves_other_outputs_comments_and_wildcards() {
        let input = "hl.monitor({output='', scale=1})\nhl.monitor({output='DP-2', scale=2})\nhl.monitor({scale=1.25, output='DP-1', mode='auto'}) -- keep\n--[[hl.monitor({output='DP-1',scale=2})]]";
        assert_eq!(
            edit(input, "DP-1", 1.5).unwrap(),
            input.replace("1.25", "1.5")
        );
        let added = edit(input, "DP-3", 1.3).unwrap();
        assert!(added.starts_with(input));
        assert_eq!(
            edit(&added, "DP-3", 1.4).unwrap(),
            added.replace("1.3", "1.4")
        );
        assert!(edit("hl.monitor({output='DP-1',scale=getScale()})", "DP-1", 1.5).is_err());
    }
}
