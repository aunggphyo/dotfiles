use super::*;
use gtk4::cairo::{Context, Format, ImageSurface};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use xml::reader::{EventReader, XmlEvent};

const FONT: &str = ".config/arch/fonts/archlucide.ttf";
#[test]
fn registry() {
    let data = manifest();
    let codes = data["codepoints"].as_object().unwrap();
    for key in ["semantic", "nativeAliases", "legacyGlyphs", "greeter"] {
        for name in data[key].as_object().unwrap().values() {
            assert!(codes.contains_key(name.as_str().unwrap()), "{key}: {name}");
        }
    }
    let hashes = data["sourceHashes"].as_object().unwrap();
    let files = glob::glob("assets/icons/lucide/*.svg")
        .unwrap()
        .map(Result::unwrap)
        .collect::<Vec<_>>();
    assert_eq!(files.len(), hashes.len());
    for file in files {
        let name = file.file_name().unwrap().to_str().unwrap();
        let src = read(&file);
        let hash = Sha256::digest(src.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        assert_eq!(hashes[name], hash, "{name}");
        let mut attrs = HashMap::new();
        for event in EventReader::from_str(&src) {
            if let XmlEvent::StartElement {
                name, attributes, ..
            } = event.unwrap()
                && name.local_name == "svg"
            {
                for a in attributes {
                    attrs.insert(a.name.local_name, a.value);
                }
            }
        }
        for (attr, want) in [
            ("viewBox", "0 0 24 24"),
            ("fill", "none"),
            ("stroke-width", "2"),
            ("stroke-linecap", "round"),
            ("stroke-linejoin", "round"),
        ] {
            assert_eq!(attrs[attr], want, "{name}");
        }
        let alias = symbolic(name.trim_end_matches(".svg"));
        assert!(
            !alias.is_symlink() && read(alias).contains(&format!("Generated from lucide/{name}"))
        );
    }
    let re = regex_lite::Regex::new(r"arch-lucide-([a-z0-9-]+)-symbolic\.svg").unwrap();
    for file in glob::glob(".config/**/*.css").unwrap() {
        let file = file.unwrap();
        for cap in re.captures_iter(&read(&file)) {
            assert!(codes.contains_key(&cap[1]), "{file:?}: {}", &cap[1]);
        }
    }
    let font = fs::read(FONT).unwrap();
    let tables = tables(&font);
    let post = tables["post"];
    let count = word(post, 32);
    assert_eq!(count, codes.len() + 1);
    let mut names = vec![".notdef"];
    let mut rest = &post[34 + 2 * count..];
    for id in 1..count {
        assert_eq!(word(post, 34 + id * 2), 257 + id);
        let len = rest[0] as usize;
        names.push(std::str::from_utf8(&rest[1..=len]).unwrap());
        rest = &rest[1 + len..];
    }
    assert!(
        tables["hmtx"]
            .as_chunks::<4>()
            .0
            .iter()
            .all(|m| word(m, 0) == 600)
    );
    let cmap = tables["cmap"];
    let format12 = &cmap[dword(cmap, 8)..];
    assert_eq!(word(format12, 0), 12);
    assert_eq!(dword(format12, 12), codes.len());
    let mut seen = HashSet::new();
    for group in format12[16..].as_chunks::<12>().0 {
        let cp = dword(group, 0);
        assert!(cp >= 0x100000 && seen.insert(cp));
        assert_eq!(cp, dword(group, 4));
        assert_eq!(codes[names[dword(group, 8)]], cp);
    }
    assert_eq!(seen.len(), codes.len());
}
fn symbolic(name: &str) -> PathBuf {
    format!("assets/icons/hicolor/scalable/actions/arch-lucide-{name}-symbolic.svg").into()
}
fn word(data: &[u8], i: usize) -> usize {
    u16::from_be_bytes(data[i..i + 2].try_into().unwrap()) as usize
}
fn dword(data: &[u8], i: usize) -> usize {
    u32::from_be_bytes(data[i..i + 4].try_into().unwrap()) as usize
}
fn tables(font: &[u8]) -> HashMap<&str, &[u8]> {
    font[12..]
        .as_chunks::<16>()
        .0
        .iter()
        .take(word(font, 4))
        .map(|entry| {
            let start = dword(entry, 8);
            (
                std::str::from_utf8(&entry[..4]).unwrap(),
                &font[start..start + dword(entry, 12)],
            )
        })
        .collect()
}
// The repository's font writer emits simple, uncompressed TrueType contours.
// Decode the stored deltas independently and draw quadratic curves with Cairo.
fn raster(glyph: &[u8]) -> Vec<u8> {
    let contours = word(glyph, 0);
    let ends = &glyph[10..10 + 2 * contours];
    let n = word(ends, ends.len() - 2) + 1;
    let flags = &glyph[12 + ends.len()..];
    let mut x = 0.;
    let mut y = 0.;
    let points: Vec<_> = (0..n)
        .map(|i| {
            x += word(flags, n + 2 * i) as i16 as f64;
            y += word(flags, 3 * n + 2 * i) as i16 as f64;
            (x, y, flags[i])
        })
        .collect();
    let mut surface = ImageSurface::create(Format::A8, 192, 192).unwrap();
    let ctx = Context::new(&surface).unwrap();
    ctx.scale(0.192, -0.192);
    ctx.translate(200., -800.);
    let mut start = 0;
    for i in 0..contours {
        let end = word(ends, i * 2);
        let (x, y, on) = points[start];
        assert_eq!(on, 1);
        ctx.move_to(x, y);
        let mut control = None;
        for &(x, y, on) in points[start + 1..=end].iter().chain([&points[start]]) {
            if on == 0 {
                assert!(control.replace((x, y)).is_none());
            } else if let Some((a, b)) = control.take() {
                let (px, py) = ctx.current_point().unwrap();
                ctx.curve_to(
                    (px + 2. * a) / 3.,
                    (py + 2. * b) / 3.,
                    (x + 2. * a) / 3.,
                    (y + 2. * b) / 3.,
                    x,
                    y,
                );
            } else {
                ctx.line_to(x, y);
            }
        }
        ctx.close_path();
        start = end + 1;
    }
    ctx.fill().unwrap();
    drop(ctx);
    surface.data().unwrap().to_vec()
}
#[test]
#[ignore = "librsvg and Fontconfig"]
fn geometry() {
    assert_eq!(
        run(Command::new("fc-query").args(["--format", "%{family}", FONT])),
        "Arch Lucide"
    );
    let tmp = tempdir().unwrap();
    let font = fs::read(FONT).unwrap();
    let tables = tables(&font);
    let cmap = tables["cmap"];
    let groups = &cmap[dword(cmap, 8) + 16..];
    let data = manifest();
    for (name, cp) in data["codepoints"].as_object().unwrap() {
        let group = groups
            .as_chunks::<12>()
            .0
            .iter()
            .find(|g| cp == dword(*g, 0))
            .unwrap();
        let id = dword(group, 8);
        let offset = dword(tables["loca"], id * 4);
        let reference = svg(
            &Path::new("assets/icons/lucide").join(format!("{name}.svg")),
            192,
            tmp.path(),
        );
        compare(
            name,
            &svg(&symbolic(name), 192, tmp.path()),
            &reference,
            0.035,
        );
        compare(name, &raster(&tables["glyf"][offset..]), &reference, 0.035);
    }
}
