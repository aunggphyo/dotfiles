//! Minimal deterministic TrueType writer for the icon-only font (no hinting/text).
//! Layout follows the OpenType specification; all offsets/checksums are big endian.
use crate::common::{Result, fail};
use kurbo::{BezPath, CubicBez, PathEl, Point};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
struct Vertex {
    x: i16,
    y: i16,
    on: bool,
}
fn point(p: Point, on: bool) -> Vertex {
    Vertex {
        x: (p.x * 1000. / 24. - 200.).round() as i16,
        y: (800. - p.y * 1000. / 24.).round() as i16,
        on,
    }
}
fn contours(path: &BezPath) -> Vec<Vec<Vertex>> {
    let mut all = vec![];
    let mut vertices = vec![];
    let mut current = Point::ZERO;
    fn finish(all: &mut Vec<Vec<Vertex>>, v: &mut Vec<Vertex>) {
        if v.len() > 1
            && v[0].x == v.last().unwrap().x
            && v[0].y == v.last().unwrap().y
            && v.last().unwrap().on
        {
            v.pop();
        }
        if !v.is_empty() {
            all.push(std::mem::take(v));
        }
    }
    for element in path.iter() {
        match element {
            PathEl::MoveTo(p) => {
                finish(&mut all, &mut vertices);
                vertices.push(point(p, true));
                current = p;
            }
            PathEl::LineTo(p) => {
                vertices.push(point(p, true));
                current = p;
            }
            PathEl::QuadTo(c, p) => {
                vertices.push(point(c, false));
                vertices.push(point(p, true));
                current = p;
            }
            PathEl::CurveTo(a, b, p) => {
                for (_, _, q) in CubicBez::new(current, a, b, p).to_quads(0.0036) {
                    vertices.push(point(q.p1, false));
                    vertices.push(point(q.p2, true));
                }
                current = p;
            }
            PathEl::ClosePath => finish(&mut all, &mut vertices),
        }
    }
    finish(&mut all, &mut vertices);
    all
}
fn u16v(out: &mut Vec<u8>, v: u16) {
    out.extend(v.to_be_bytes());
}
fn i16v(out: &mut Vec<u8>, v: i16) {
    out.extend(v.to_be_bytes());
}
fn u32v(out: &mut Vec<u8>, v: u32) {
    out.extend(v.to_be_bytes());
}
fn set16(out: &mut [u8], offset: usize, v: i16) {
    out[offset..offset + 2].copy_from_slice(&v.to_be_bytes());
}
fn set32(out: &mut [u8], offset: usize, v: u32) {
    out[offset..offset + 4].copy_from_slice(&v.to_be_bytes());
}
fn pad(out: &mut Vec<u8>) {
    while out.len() % 4 != 0 {
        out.push(0);
    }
}
fn sum(bytes: &[u8]) -> u32 {
    bytes.chunks(4).fold(0u32, |acc, c| {
        let mut a = [0; 4];
        a[..c.len()].copy_from_slice(c);
        acc.wrapping_add(u32::from_be_bytes(a))
    })
}
fn bounds(contours: &[Vec<Vertex>]) -> [i16; 4] {
    let mut iter = contours.iter().flatten();
    let Some(first) = iter.next() else {
        return [0; 4];
    };
    iter.fold([first.x, first.y, first.x, first.y], |b, p| {
        [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)]
    })
}
pub fn build(
    manifest: &Value,
    paths: &BTreeMap<String, BezPath>,
    license: &str,
) -> Result<Vec<u8>> {
    let names: Vec<_> = std::iter::once(".notdef")
        .chain(paths.keys().map(String::as_str))
        .collect();
    let mut tables: BTreeMap<&str, Vec<u8>> = BTreeMap::new();
    let (mut glyf, mut loca, mut hmtx) = (vec![], vec![], vec![]);
    let (mut max_points, mut max_contours) = (0, 0);
    let mut bbox = [0i16; 4];
    for (id, name) in names.iter().enumerate() {
        u32v(&mut loca, glyf.len() as u32);
        let c = paths.get(*name).map(contours).unwrap_or_default();
        let bounds = bounds(&c);
        if id > 0 {
            bbox = [
                bbox[0].min(bounds[0]),
                bbox[1].min(bounds[1]),
                bbox[2].max(bounds[2]),
                bbox[3].max(bounds[3]),
            ];
        }
        let points: Vec<_> = c.iter().flatten().copied().collect();
        if points.len() > u16::MAX as usize || c.len() > i16::MAX as usize {
            return fail("Icon glyph too complex");
        }
        max_points = max_points.max(points.len());
        max_contours = max_contours.max(c.len());
        i16v(&mut glyf, c.len() as i16);
        for v in bounds {
            i16v(&mut glyf, v);
        }
        let mut count = 0;
        for contour in &c {
            count += contour.len();
            u16v(&mut glyf, (count - 1) as u16);
        }
        u16v(&mut glyf, 0);
        glyf.extend(points.iter().map(|p| u8::from(p.on)));
        let mut last = 0i16;
        for p in &points {
            i16v(&mut glyf, p.x - last);
            last = p.x;
        }
        last = 0;
        for p in &points {
            i16v(&mut glyf, p.y - last);
            last = p.y;
        }
        pad(&mut glyf);
        u16v(&mut hmtx, 600);
        i16v(&mut hmtx, bounds[0]);
    }
    u32v(&mut loca, glyf.len() as u32);
    tables.insert("glyf", glyf);
    tables.insert("loca", loca);
    tables.insert("hmtx", hmtx);
    let mut head = vec![0; 54];
    set32(&mut head, 0, 0x10000);
    set32(&mut head, 4, 0x10000);
    set32(&mut head, 12, 0x5f0f3cf5);
    set16(&mut head, 16, 3);
    set16(&mut head, 18, 1000);
    for offset in [20, 28] {
        head[offset..offset + 8].copy_from_slice(&3786912000u64.to_be_bytes());
    }
    for (i, v) in bbox.iter().enumerate() {
        set16(&mut head, 36 + i * 2, *v);
    }
    set16(&mut head, 46, 8);
    set16(&mut head, 48, 2);
    set16(&mut head, 50, 1);
    tables.insert("head", head);
    let mut hhea = vec![0; 36];
    set32(&mut hhea, 0, 0x10000);
    set16(&mut hhea, 4, 800);
    set16(&mut hhea, 6, -200);
    set16(&mut hhea, 10, 600);
    set16(&mut hhea, 12, bbox[0]);
    set16(&mut hhea, 14, 600 - bbox[2]);
    set16(&mut hhea, 16, bbox[2]);
    set16(&mut hhea, 18, 1);
    set16(&mut hhea, 34, names.len() as i16);
    tables.insert("hhea", hhea);
    let mut maxp = vec![0; 32];
    set32(&mut maxp, 0, 0x10000);
    set16(&mut maxp, 4, names.len() as i16);
    set16(&mut maxp, 6, max_points as i16);
    set16(&mut maxp, 8, max_contours as i16);
    set16(&mut maxp, 14, 1);
    tables.insert("maxp", maxp);
    let mut groups = vec![];
    for (name, point) in manifest["codepoints"].as_object().unwrap() {
        let p = point.as_u64().unwrap() as u32;
        let id = names.iter().position(|n| *n == name).unwrap() as u32;
        groups.push((p, id));
    }
    groups.sort_unstable();
    let mut cmap = vec![];
    for v in [0, 2, 0, 4] {
        u16v(&mut cmap, v);
    }
    u32v(&mut cmap, 20);
    u16v(&mut cmap, 3);
    u16v(&mut cmap, 10);
    u32v(&mut cmap, 20);
    u16v(&mut cmap, 12);
    u16v(&mut cmap, 0);
    u32v(&mut cmap, 16 + groups.len() as u32 * 12);
    u32v(&mut cmap, 0);
    u32v(&mut cmap, groups.len() as u32);
    for (p, id) in groups {
        u32v(&mut cmap, p);
        u32v(&mut cmap, p);
        u32v(&mut cmap, id);
    }
    tables.insert("cmap", cmap);
    let mut os2 = vec![0; 96];
    set16(&mut os2, 0, 4);
    set16(&mut os2, 2, 600);
    set16(&mut os2, 4, 400);
    set16(&mut os2, 6, 5);
    for (offset, value) in [
        (10, 650),
        (12, 600),
        (16, 75),
        (18, 650),
        (20, 600),
        (24, 350),
        (26, 50),
        (28, 250),
    ] {
        set16(&mut os2, offset, value);
    }
    set32(&mut os2, 46, 1 << 25);
    set32(&mut os2, 50, 1 << 26);
    os2[58..62].copy_from_slice(b"ARCH");
    set16(&mut os2, 62, 64);
    set16(&mut os2, 64, -1);
    set16(&mut os2, 66, -1);
    for (offset, value) in [(68, 800), (70, -200), (74, 800), (76, 200)] {
        set16(&mut os2, offset, value);
    }
    tables.insert("OS/2", os2);
    let mut post = vec![0; 32];
    set32(&mut post, 0, 0x20000);
    set16(&mut post, 8, -100);
    set16(&mut post, 10, 50);
    set32(&mut post, 12, 1);
    u16v(&mut post, names.len() as u16);
    u16v(&mut post, 0);
    for i in 1..names.len() {
        u16v(&mut post, (257 + i) as u16);
    }
    for name in &names[1..] {
        post.push(name.len() as u8);
        post.extend(name.as_bytes());
    }
    tables.insert("post", post);
    let strings = [
        (0, license.to_string()),
        (1, "Arch Lucide".into()),
        (2, "Regular".into()),
        (
            3,
            format!("ArchLucide-{}", manifest["revision"].as_str().unwrap()),
        ),
        (4, "Arch Lucide".into()),
        (5, "Version 1.000".into()),
        (6, "ArchLucide".into()),
    ];
    let (mut name, mut data) = (vec![], vec![]);
    u16v(&mut name, 0);
    u16v(&mut name, strings.len() as u16);
    u16v(&mut name, (6 + 12 * strings.len()) as u16);
    for (id, text) in strings {
        let encoded: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
        for v in [3, 1, 0x409, id, encoded.len() as u16, data.len() as u16] {
            u16v(&mut name, v);
        }
        data.extend(encoded);
    }
    name.extend(data);
    tables.insert("name", name);
    let count = tables.len();
    let power = (count as u32).ilog2();
    let mut file = vec![];
    u32v(&mut file, 0x10000);
    u16v(&mut file, count as u16);
    u16v(&mut file, (16 * (1 << power)) as u16);
    u16v(&mut file, power as u16);
    u16v(&mut file, (count * 16 - 16 * (1 << power)) as u16);
    let (mut body, mut head_offset) = (vec![], 0);
    let directory = 12 + 16 * count;
    for (tag, table) in tables {
        let offset = directory + body.len();
        if tag == "head" {
            head_offset = offset;
        }
        file.extend(tag.as_bytes());
        u32v(&mut file, sum(&table));
        u32v(&mut file, offset as u32);
        u32v(&mut file, table.len() as u32);
        body.extend(table);
        pad(&mut body);
    }
    file.extend(body);
    let checksum = 0xb1b0afbAu32.wrapping_sub(sum(&file));
    set32(&mut file, head_offset + 8, checksum);
    Ok(file)
}
