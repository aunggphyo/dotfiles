//! Offline development-only SVG stroke conversion. No external programs or GUI toolkit.
mod font;
use crate::common::{Result, fail, hash, repo};
use kurbo::{
    BezPath, Cap, Circle, Join, PathEl, Point, QuadBez, RoundedRect, Shape, Stroke, StrokeOpts,
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fmt::Write as _, fs, path::Path};
use xml::reader::{EventReader, XmlEvent};

fn outline(svg: &str) -> Result<BezPath> {
    let mut output = BezPath::new();
    for event in EventReader::from_str(svg) {
        let XmlEvent::StartElement {
            name, attributes, ..
        } = event?
        else {
            continue;
        };
        let attributes: BTreeMap<_, _> = attributes
            .into_iter()
            .map(|a| (a.name.local_name, a.value))
            .collect();
        let get = |key: &str| attributes.get(key).map(String::as_str);
        let number = |key: &str, default: f64| -> Result<f64> {
            Ok(get(key).map(str::parse).transpose()?.unwrap_or(default))
        };
        if name.local_name == "svg" {
            if get("fill") != Some("none")
                || get("viewBox") != Some("0 0 24 24")
                || get("stroke-width") != Some("2")
                || get("stroke-linecap") != Some("round")
                || get("stroke-linejoin") != Some("round")
            {
                return fail("Expected Lucide 24×24, 2-unit round strokes");
            }
            continue;
        }
        for (key, expected) in [
            ("stroke-width", "2"),
            ("stroke-linecap", "round"),
            ("stroke-linejoin", "round"),
        ] {
            if get(key).is_some_and(|value| value != expected) {
                return fail(format!("Unsupported SVG {key}"));
            }
        }
        if get("transform").is_some() {
            return fail("Unsupported SVG transform");
        }
        let path = match name.local_name.as_str() {
            "path" => BezPath::from_svg(get("d").ok_or("Missing SVG path")?)?,
            "rect" => {
                let (x, y, w, h) = (
                    number("x", 0.)?,
                    number("y", 0.)?,
                    number("width", 0.)?,
                    number("height", 0.)?,
                );
                let rx = number("rx", 0.)?;
                if number("ry", rx)? != rx {
                    return fail("Unsupported asymmetric rectangle radius");
                }
                RoundedRect::new(x, y, x + w, y + h, rx).to_path(0.0001)
            }
            "circle" => Circle::new((number("cx", 0.)?, number("cy", 0.)?), number("r", 0.)?)
                .to_path(0.0001),
            "line" => {
                let mut p = BezPath::new();
                p.move_to((number("x1", 0.)?, number("y1", 0.)?));
                p.line_to((number("x2", 0.)?, number("y2", 0.)?));
                p
            }
            other => return fail(format!("Unsupported Lucide SVG element: {other}")),
        };
        // Preserve any explicitly filled upstream details in addition to strokes.
        if get("fill").is_some_and(|value| value != "none") {
            output.extend(path.iter());
        }
        if get("stroke") != Some("none") {
            output.extend(
                kurbo::stroke(
                    path.iter(),
                    &Stroke::new(2.).with_join(Join::Round).with_caps(Cap::Round),
                    &StrokeOpts::default(),
                    0.001,
                )
                .iter(),
            );
        }
    }
    if output.is_empty() || !output.is_finite() {
        return fail("Invalid or empty Lucide outline");
    }
    Ok(output)
}
fn ass(path: &BezPath) -> String {
    let mut text = String::new();
    let mut current = Point::ZERO;
    let mut start = Point::ZERO;
    for element in path.iter() {
        match element {
            PathEl::MoveTo(p) => {
                write!(text, "m {:.4} {:.4} ", p.x, p.y).unwrap();
                start = p;
                current = p;
            }
            PathEl::LineTo(p) => {
                write!(text, "l {:.4} {:.4} ", p.x, p.y).unwrap();
                current = p;
            }
            PathEl::CurveTo(a, b, p) => {
                write!(
                    text,
                    "b {:.4} {:.4} {:.4} {:.4} {:.4} {:.4} ",
                    a.x, a.y, b.x, b.y, p.x, p.y
                )
                .unwrap();
                current = p;
            }
            PathEl::QuadTo(a, p) => {
                let c = QuadBez::new(current, a, p).raise();
                write!(
                    text,
                    "b {:.4} {:.4} {:.4} {:.4} {:.4} {:.4} ",
                    c.p1.x, c.p1.y, c.p2.x, c.p2.y, p.x, p.y
                )
                .unwrap();
                current = p;
            }
            PathEl::ClosePath => {
                if current != start {
                    write!(text, "l {:.4} {:.4} ", start.x, start.y).unwrap();
                }
                current = start;
            }
        }
    }
    text.trim_end().into()
}
fn write(path: &Path, bytes: impl AsRef<[u8]>) -> Result<()> {
    let bytes = bytes.as_ref();
    if fs::read(path).ok().as_deref() != Some(bytes) {
        use std::io::Write;
        fs::create_dir_all(path.parent().unwrap())?;
        let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        file.write_all(bytes)?;
        use std::os::unix::fs::PermissionsExt;
        file.as_file()
            .set_permissions(fs::Permissions::from_mode(0o644))?;
        file.persist(path)?;
    }
    Ok(())
}
pub fn run() -> Result<()> {
    let root = repo();
    let assets = root.join("assets/icons");
    let source = assets.join("lucide");
    let mut manifest: Value = serde_json::from_slice(&fs::read(source.join("manifest.json"))?)?;
    let license = fs::read_to_string(source.join("LICENSE"))?;
    let mut outlines = BTreeMap::new();
    let mut paths = BTreeMap::new();
    let mut hashes = BTreeMap::new();
    for name in manifest["codepoints"]
        .as_object()
        .ok_or("Missing codepoints")?
        .keys()
    {
        let file = source.join(format!("{name}.svg"));
        let path = outline(&fs::read_to_string(&file)?)
            .map_err(|error| format!("{}: {error}", file.display()))?;
        outlines.insert(name.clone(), ass(&path));
        paths.insert(name.clone(), path);
        hashes.insert(format!("{name}.svg"), hash(&file)?);
    }
    let actions = assets.join("hicolor/scalable/actions");
    for (name, path) in &paths {
        let svg = format!(
            "<!-- Generated from lucide/{name}.svg; see lucide/LICENSE. -->\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\"><path fill=\"#2e3436\" d=\"{}\"/></svg>\n",
            path.to_svg()
        );
        write(
            &actions.join(format!("arch-lucide-{name}-symbolic.svg")),
            svg,
        )?;
    }
    write(
        &root.join(".config/arch/fonts/ArchLucide.ttf"),
        font::build(&manifest, &paths, &license)?,
    )?;
    let mut lua = format!(
        "-- Generated by arch icons generate; source: assets/icons/lucide.\n-- Lucide revision: {}\n--[[{license}]]\nlocal paths = {{\n",
        manifest["revision"].as_str().unwrap()
    );
    let mut names: Vec<_> = manifest["mpv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    names.sort();
    for name in names {
        writeln!(lua, "    [\"{name}\"] = \"{}\",", outlines[name]).unwrap();
    }
    lua.push_str("}\n");
    lua.push_str(include_str!("ass-registry.lua.in"));
    write(&root.join(".config/mpv/arch-icons.lua"), lua)?;
    let mut lookup = manifest["legacyGlyphs"].as_object().unwrap().clone();
    for (name, point) in manifest["codepoints"].as_object().unwrap() {
        lookup.insert(
            char::from_u32(point.as_u64().unwrap() as u32)
                .unwrap()
                .to_string(),
            json!(name),
        );
    }
    let js = format!(
        "// Generated from the shared Lucide manifest.\n.pragma library\nvar glyphs = {};\nvar semantic = {};\nfunction resolve(value) {{ return glyphs[value] || semantic[value] || value; }}\n",
        serde_json::to_string(&lookup)?,
        serde_json::to_string(&manifest["semantic"])?
    );
    write(&root.join(".config/quickshell/shared/Lucide.js"), js)?;
    let greeter: BTreeMap<_, _> = manifest["greeter"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(alias, name)| (alias, paths[name.as_str().unwrap()].to_svg()))
        .collect();
    write(
        &root.join(".config/sddm/theme/components/LucidePaths.js"),
        format!(
            "// Generated from the shared Lucide manifest; same ISC/MIT notices as the SVGs.\n/*{license}*/\n.pragma library\nvar paths = {};\n",
            serde_json::to_string(&greeter)?
        ),
    )?;
    manifest["sourceHashes"] = serde_json::to_value(hashes)?;
    write(
        &source.join("manifest.json"),
        serde_json::to_string_pretty(&manifest)? + "\n",
    )?;
    println!(
        "Generated {} Lucide icons using Rust. Deployment requires arch install --apply.",
        paths.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_non_lucide_geometry_contract() {
        assert!(outline("<svg viewBox=\"0 0 16 16\"><path d=\"M0 0L1 1\"/></svg>").is_err());
        assert!(outline("<svg viewBox=\"0 0 24 24\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><image/></svg>").is_err());
    }
    #[test]
    fn generated_font_has_a_valid_deterministic_sfnt_checksum() {
        let manifest = super::super::manifest();
        let source = repo().join("assets/icons/lucide");
        let mut paths = BTreeMap::new();
        for name in manifest["codepoints"].as_object().unwrap().keys() {
            paths.insert(
                name.clone(),
                outline(&fs::read_to_string(source.join(format!("{name}.svg"))).unwrap()).unwrap(),
            );
        }
        let license = fs::read_to_string(source.join("LICENSE")).unwrap();
        let first = font::build(manifest, &paths, &license).unwrap();
        assert_eq!(&first[..4], &[0, 1, 0, 0]);
        let sum = first.chunks(4).fold(0u32, |acc, chunk| {
            let mut word = [0; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            acc.wrapping_add(u32::from_be_bytes(word))
        });
        assert_eq!(sum, 0xb1b0afba, "OpenType checksum adjustment");
        assert_eq!(first, font::build(manifest, &paths, &license).unwrap());
    }
}
