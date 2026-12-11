//! Shared Waybar-derived tokens for Quickshell and the Google Search popup.
use crate::common::{Result, fail, home};
use regex_lite::Regex;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    env, fs,
    path::{Path, PathBuf},
};

type Colors = HashMap<String, String>;

fn expand(path: &Path) -> Result<PathBuf> {
    let path = path.to_string_lossy();
    Ok(if path == "~" {
        home()?
    } else if let Some(rest) = path.strip_prefix("~/") {
        home()?.join(rest)
    } else {
        PathBuf::from(path.as_ref())
    })
}

fn read_css(
    path: &Path,
    sources: &mut Vec<String>,
    visited: &mut HashSet<PathBuf>,
) -> Result<String> {
    let path = std::path::absolute(expand(path)?)?;
    let resolved = path.canonicalize()?;
    for source in [&path, &resolved] {
        let source = source.to_string_lossy().into_owned();
        if !sources.contains(&source) {
            sources.push(source);
        }
    }
    if !visited.insert(resolved) {
        return Ok(String::new());
    }
    let comments = Regex::new(r"/\*[\s\S]*?\*/")?;
    let text = fs::read_to_string(&path)?;
    let text = comments.replace_all(&text, "");
    let imports = Regex::new(r#"@import\s+(?:url\()?['"]([^'"]+)['"]\)?\s*;"#)?;
    let mut css = String::new();
    let mut end = 0;
    for entry in imports.captures_iter(&text) {
        let full = entry.get(0).unwrap();
        css.push_str(&text[end..full.start()]);
        let import = expand(Path::new(&entry[1]))?;
        let import = if import.is_absolute() {
            import
        } else {
            path.parent().unwrap().join(import)
        };
        css.push_str(&read_css(&import, sources, visited)?);
        end = full.end();
    }
    css.push_str(&text[end..]);
    Ok(css)
}

fn rgba(value: &str, colors: &Colors, stack: &mut Vec<String>) -> Result<[f64; 4]> {
    let value = value.trim();
    if let Some(name) = value.strip_prefix('@') {
        if stack.iter().any(|s| s == name) {
            return fail("Circular Waybar color reference");
        }
        let value = colors
            .get(name)
            .ok_or_else(|| format!("Missing Waybar color: {name}"))?;
        stack.push(name.into());
        let result = rgba(value, colors, stack);
        stack.pop();
        return result;
    }
    if value == "transparent" {
        return Ok([0.; 4]);
    }
    if let Some(hex) = value.strip_prefix('#') {
        if !hex.is_ascii() {
            return fail("Invalid Waybar hex color");
        }
        let hex = if matches!(hex.len(), 3 | 4) {
            hex.chars().flat_map(|c| [c, c]).collect::<String>()
        } else {
            hex.to_owned()
        };
        if !matches!(hex.len(), 6 | 8) {
            return fail("Invalid Waybar hex color");
        }
        let mut channels = [1.; 4];
        for i in 0..hex.len() / 2 {
            channels[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)? as f64 / 255.;
        }
        return Ok(channels);
    }
    if let Some(inner) = value
        .strip_prefix("alpha(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let (color, alpha) = inner.rsplit_once(',').ok_or("Invalid Waybar alpha color")?;
        let mut channels = rgba(color, colors, stack)?;
        channels[3] *= alpha.trim().parse::<f64>()?;
        return Ok(channels);
    }
    if let Some(inner) = value
        .strip_prefix("rgba(")
        .or_else(|| value.strip_prefix("rgb("))
        .and_then(|s| s.strip_suffix(')'))
    {
        let parts: Vec<_> = inner.split(',').map(str::trim).collect();
        if !matches!(parts.len(), 3 | 4) {
            return fail("Invalid Waybar RGB color");
        }
        let mut channels = [1.; 4];
        for (i, part) in parts.iter().enumerate() {
            channels[i] = if let Some(percent) = part.strip_suffix('%') {
                percent.parse::<f64>()? / 100.
            } else {
                part.parse::<f64>()? / if i == 3 { 1. } else { 255. }
            };
        }
        return Ok(channels);
    }
    fail(format!("Unsupported Waybar color expression: {value}"))
}

fn px(value: &str) -> Result<f64> {
    Ok(value.trim().trim_end_matches("px").parse()?)
}
fn byte(value: f64) -> u8 {
    (value.clamp(0., 1.) * 255.).round_ties_even() as u8
}

fn theme(path: &Path) -> Result<Value> {
    let mut sources = Vec::new();
    let css = read_css(path, &mut sources, &mut HashSet::new())?;
    let definitions = Regex::new(r"@define-color\s+([\w-]+)\s+([^;]+);")?;
    let colors: Colors = definitions
        .captures_iter(&css)
        .map(|c| (c[1].into(), c[2].into()))
        .collect();
    let css = definitions.replace_all(&css, "");
    let mut rules = HashMap::new();
    let blocks = Regex::new(r"([^{}]+)\{([^{}]*)\}")?;
    let declarations = Regex::new(r"([\w-]+)\s*:\s*([^;]+);")?;
    for block in blocks.captures_iter(&css) {
        if block[1]
            .split(',')
            .map(str::trim)
            .any(|s| matches!(s, "*" | ".module" | ".module:not(#custom-separator)"))
        {
            for declaration in declarations.captures_iter(&block[2]) {
                let key = declaration[1].to_owned();
                // A later border shorthand supersedes an earlier width longhand.
                if key == "border" {
                    rules.remove("border-width");
                }
                rules.insert(key, declaration[2].trim().to_owned());
            }
        }
    }
    let required = |name: &str| -> Result<&str> {
        rules
            .get(name)
            .map(String::as_str)
            .ok_or_else(|| format!("Missing Waybar property: {name}").into())
    };
    let border = rules
        .get("border-width")
        .or_else(|| rules.get("border"))
        .map(String::as_str)
        .unwrap_or("0")
        .split_whitespace()
        .next()
        .unwrap_or("0");
    let border_width = if matches!(border, "none" | "hidden") {
        0.
    } else {
        px(border)?
    };
    let family = required("font-family")?
        .split(',')
        .next()
        .unwrap()
        .trim()
        .trim_matches(['\'', '"']);
    let bold = matches!(
        rules.get("font-weight").map(String::as_str),
        Some("bold" | "600" | "700" | "800" | "900")
    );
    let radius = px(required("border-radius")?)?;
    let opacity: f64 = rules
        .get("opacity")
        .map(String::as_str)
        .unwrap_or("1")
        .parse()?;
    let mut values = HashMap::new();
    let mut result = json!({
        "fontFamily":family,"fontBold":bold,"radius":radius,"opacity":opacity,"borderWidth":border_width,
        "searchPaddingY":8,"sectionPaddingX":16,"footerPaddingY":4,"iconGap":12,
        "listPaddingY":4,"listPaddingX":8,"rowPaddingY":4,"rowPaddingX":8,"sources":sources
    });
    for (name, token) in [
        ("surface", "waybar_surface"),
        ("text", "waybar_text"),
        ("muted", "waybar_muted"),
        ("border", "waybar_border"),
        ("hover", "waybar_hover"),
        ("hoverText", "waybar_hover_text"),
        (
            "accent",
            if colors.contains_key("waybar_accent") {
                "waybar_accent"
            } else {
                "waybar_hover_text"
            },
        ),
        ("hoverBorder", "waybar_hover_border"),
    ] {
        let channels = rgba(&format!("@{token}"), &colors, &mut Vec::new())?;
        let [r, g, b, a] = channels.map(byte);
        result[name] = json!(format!("#{a:02x}{r:02x}{g:02x}{b:02x}"));
        values.insert(name, channels);
    }
    let color = |name: &str| {
        let [r, g, b, a] = values[name];
        format!(
            "rgba({}, {}, {}, {:.3}%)",
            byte(r),
            byte(g),
            byte(b),
            a * opacity * 100.
        )
    };
    // Search text stays regular even when the bar modules use bold labels.
    let font = |size| serde_json::to_string(&format!("{family} {size}")).unwrap();
    let text = color("text");
    let border = color("border");
    let muted = color("muted");
    let accent = color("accent");
    let search_padding = format!(
        "{}px {}px",
        result["searchPaddingY"], result["sectionPaddingX"]
    );
    let footer_padding = format!(
        "{}px {}px",
        result["footerPaddingY"], result["sectionPaddingX"]
    );
    result["rofi"] = json!([
        format!("* {{ text-color: {text}; border-color: {border}; font: {}; }}",font(11)),
        format!("window {{ background-color: {}; border: {border_width}px; border-color: {border}; border-radius: {radius}px; }}",color("surface")),
        format!("inputbar {{ padding: {search_padding}; }}"),
        format!("entry {{ font: {}; text-color: {text}; placeholder-color: {muted}; }}",font(14)),
        format!("textbox-google {{ font: {}; text-color: {muted}; }}",font(16)),
        format!("textbox-escape {{ font: {}; text-color: {muted}; }}",font(9)),
        format!("message {{ padding: {footer_padding}; border-color: {border}; }}"),
        format!("message textbox {{ text-color: {muted}; }}"),
        format!("textbox-search {{ font: {}; text-color: {muted}; }}",font(16)),
        format!("element-text {{ font: {}; }}",font(11)),
        format!("element selected.normal, element selected.active, element selected.urgent, element-text selected.normal, element-text selected.active, element-text selected.urgent {{ text-color: var(selected-entry-text, {accent}); }}"),
        format!("footer {{ padding: {footer_padding}; border-color: {border}; }}"),
        format!("textbox-navigation {{ font: {}; text-color: {muted}; }}",font(9)),
        format!("textbox-open {{ font: {}; text-color: {text}; background-color: {}; border-color: {border}; }}",font(9),color("hover")),
    ].join("\n"));
    Ok(result)
}

pub fn rofi_theme(style: &Path) -> Result<String> {
    let appearance = theme(style)?["rofi"]
        .as_str()
        .ok_or("Missing Rofi theme tokens")?
        .to_owned();
    // These menus use the roomier Spotlight header/footer proportions.
    Ok(format!(
        "{appearance}\ninputbar {{ padding: 16px 20px; }}\nfooter {{ padding: 12px 20px; }}"
    ))
}

pub fn main(args: &[String]) -> Result<()> {
    let mut rofi = false;
    let mut style = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--rofi" => rofi = true,
            "--style" => style = Some(PathBuf::from(args.next().ok_or("Missing --style path")?)),
            _ => return fail("Usage: arch desktop popup-theme [--rofi] [--style PATH]"),
        }
    }
    let config = match env::var_os("XDG_CONFIG_HOME").filter(|s| !s.is_empty()) {
        Some(path) => PathBuf::from(path),
        None => home()?.join(".config"),
    };
    let result = theme(&style.unwrap_or_else(|| config.join("hypr/waybar/style.css")))?;
    if rofi {
        println!("{}", result["rofi"].as_str().unwrap());
    } else {
        println!("{}", serde_json::to_string(&result)?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn colors_handle_aliases_alpha_and_cycles() {
        let colors = Colors::from([
            ("base".into(), "#1234".into()),
            ("alias".into(), "alpha(@base, 0.5)".into()),
            ("cycle".into(), "@cycle".into()),
        ]);
        assert_eq!(
            rgba("@alias", &colors, &mut vec![]).unwrap()[3],
            68. / 255. * 0.5
        );
        assert!(rgba("@cycle", &colors, &mut vec![]).is_err());
        assert!(rgba("rgb(1,2)", &colors, &mut vec![]).is_err());
        assert_eq!(
            rgba("rgba(10%,20%,30%,40%)", &colors, &mut vec![]).unwrap(),
            [0.1, 0.2, 0.3, 0.4]
        );
    }
    #[test]
    fn imports_symlinks_and_base_shape_share_rofi_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let palette = dir.path().join("palette.css");
        let style = dir.path().join("style.css");
        let link = dir.path().join("selected.css");
        let css = fs::read_to_string(crate::common::repo().join(".config/hypr/waybar/style.css"))
            .unwrap();
        fs::write(&palette,css+"\n.module:not(#custom-separator) { border: 2px solid @waybar_border; border-radius: 9px; opacity: 0.85; font-family: 'Noto Sans'; font-weight: normal; }\n.module:hover {border-radius: 99px;}").unwrap();
        fs::write(&style, "@import url(\"palette.css\");").unwrap();
        std::os::unix::fs::symlink(&style, &link).unwrap();
        let t = theme(&link).unwrap();
        assert_eq!(t["radius"], 9.);
        assert_eq!(t["borderWidth"], 2.);
        assert_eq!(t["opacity"], 0.85);
        assert_eq!(t["fontFamily"], "Noto Sans");
        assert_eq!(t["fontBold"], false);
        for p in [&link, &style, &palette] {
            assert!(t["sources"].as_array().unwrap().contains(&json!(p)));
        }
        let rofi = t["rofi"].as_str().unwrap();
        assert!(
            rofi.contains("border: 2px;")
                && rofi.contains("border-radius: 9px;")
                && rofi.contains("85.000%")
        );
        fs::write(&style, "@import 'selected.css';").unwrap();
        assert!(theme(&link).is_err()); // Import cycles terminate; missing tokens are an error.
    }
}
