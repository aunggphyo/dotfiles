//! Hyprview geometry ported from the bundled qs_hyprview layouts (GPL-3.0).
//! Coordinates stay in Qt logical pixels. Only Qt owns the live window handles.
use crate::common::Result;
use serde::{Deserialize, Serialize};
use std::{
    f64::consts::{PI, TAU},
    io::{self, BufRead, Write},
};

#[derive(Deserialize)]
struct Request {
    revision: u64,
    layout: String,
    width: f64,
    height: f64,
    query: String,
    windows: Vec<Window>,
}

#[derive(Deserialize)]
struct Window {
    index: usize,
    workspace: Option<i64>,
    y: f64,
    width: f64,
    height: f64,
    active: bool,
    fields: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Tile {
    index: usize,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    rotation: f64,
    z_index: usize,
}

#[derive(Clone, Copy)]
struct Area {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Area {
    fn inset(self, sx: f64, sy: f64) -> Self {
        let (w, h) = (self.w * sx, self.h * sy);
        Self {
            x: self.x + (self.w - w) / 2.,
            y: self.y + (self.h - h) / 2.,
            w,
            h,
        }
    }
    fn gap(self) -> f64 {
        (self.w.min(self.h) * 0.08).clamp(12., 32.)
    }
}

impl Window {
    fn tile(&self, x: f64, y: f64, width: f64, height: f64) -> Tile {
        Tile {
            index: self.index,
            x,
            y,
            width,
            height,
            rotation: 0.,
            z_index: 0,
        }
    }
    fn fit(&self, w: f64, h: f64) -> (f64, f64) {
        let scale = (w / self.width).min(h / self.height);
        (self.width * scale, self.height * scale)
    }
    fn centered(&self, area: Area) -> Tile {
        let (w, h) = self.fit(area.w, area.h);
        self.tile(area.x + (area.w - w) / 2., area.y + (area.h - h) / 2., w, h)
    }
    fn aspect(&self) -> f64 {
        self.width / self.height
    }
}

fn layout(mut req: Request) -> Vec<Tile> {
    let area = Area {
        x: 0.,
        y: 0.,
        w: req.width,
        h: req.height,
    };
    let query = req.query.to_lowercase();
    let wins = &mut req.windows;
    wins.retain(|win| {
        win.workspace.is_some()
            && win.y + win.height > 0.
            && (query.is_empty()
                || win
                    .fields
                    .iter()
                    .any(|field| field.to_lowercase().contains(&query)))
    });
    if wins.is_empty() || area.w <= 0. || area.h <= 0. {
        return vec![];
    }
    let focus_first = matches!(req.layout.as_str(), "hero" | "spiral" | "satellite");
    wins.sort_by_key(|win| (focus_first && !win.active, win.workspace));
    let fallback = if req.layout == "justified" { 1. } else { 100. };
    for win in wins.iter_mut() {
        if win.width <= 0. {
            win.width = fallback;
        }
        if win.height <= 0. {
            win.height = fallback;
        }
    }
    match req.layout.as_str() {
        "justified" => rows(wins, area.inset(0.9, 0.9), area.gap(), area.h * 0.3),
        "bands" => bands(wins, area),
        "masonry" => masonry(wins, area),
        "hero" => hero(wins, area),
        "spiral" => spiral(wins, area),
        "satellite" => satellite(wins, area),
        "staggered" => staggered(wins, area),
        "columnar" => columnar(wins, area),
        "vortex" => vortex(wins, area),
        _ => grid(
            wins,
            area.inset(0.9, 0.9),
            area.w.min(area.h) * 0.03,
            Grid::Packed,
        ),
    }
}

fn cell(length: f64, count: usize, gap: f64) -> f64 {
    (length - gap * (count - 1) as f64) / count as f64
}

#[derive(PartialEq)]
enum Grid {
    Packed,
    HeroStack,
    SpiralTail,
}

fn grid(wins: &[Window], area: Area, gap: f64, mode: Grid) -> Vec<Tile> {
    let n = wins.len();
    if n == 0 {
        return vec![];
    }
    let mut cols = 1;
    let mut best = 0.;
    let hero = mode == Grid::HeroStack;
    if !hero || cell(area.h, n, gap) <= area.h * 0.15 {
        for c in (if hero { 2 } else { 1 })..=n {
            let scale = (cell(area.w, c, gap) / (16. / 9.)).min(cell(area.h, n.div_ceil(c), gap));
            if scale > best {
                best = scale;
                cols = c;
            }
        }
    }
    let rows = n.div_ceil(cols);
    let (cw, ch) = (cell(area.w, cols, gap), cell(area.h, rows, gap));
    let start_y = area.y + (area.h - (rows as f64 * ch + (rows - 1) as f64 * gap)) / 2.;
    let mut tiles = Vec::with_capacity(n);
    for (r, row) in wins.chunks(cols).enumerate() {
        let y = start_y + r as f64 * (ch + gap);
        let row_width = if mode == Grid::Packed {
            row.iter().map(|w| w.fit(cw, ch).0).sum::<f64>()
        } else {
            row.len() as f64 * cw
        };
        let mut x = area.x;
        if !hero {
            x += (area.w - (row_width + (row.len() - 1) as f64 * gap)) / 2.;
        }
        for win in row {
            let mut tile = win.centered(Area { x, y, w: cw, h: ch });
            if mode == Grid::Packed {
                tile.x = x;
                x += tile.width + gap;
            } else {
                x += cw + gap;
            }
            tiles.push(tile);
        }
    }
    tiles
}

fn hero(wins: &[Window], outer: Area) -> Vec<Tile> {
    let gap = outer.gap();
    let a = outer.inset(0.9, 0.9);
    let w = a.w * 0.4;
    let mut tiles = vec![wins[0].centered(Area { w, ..a })];
    tiles.extend(grid(
        &wins[1..],
        Area {
            x: a.x + w + gap,
            w: a.w - w - gap,
            ..a
        },
        gap,
        Grid::HeroStack,
    ));
    tiles
}

fn spiral(wins: &[Window], outer: Area) -> Vec<Tile> {
    let gap = (outer.w * 0.008).clamp(8., 24.);
    let mut a = outer.inset(0.9, 0.9);
    let splits = (wins.len() - 1).min(3);
    let mut tiles = Vec::with_capacity(wins.len());
    for (i, win) in wins[..splits].iter().enumerate() {
        let g = if i == 0 { gap * 3. } else { gap };
        let mut part = a;
        if a.w > a.h {
            part.w = (a.w - g) / 2.;
            a.x += part.w + g;
            a.w -= part.w + g;
        } else {
            part.h = (a.h - g) / 2.;
            a.y += part.h + g;
            a.h -= part.h + g;
        }
        tiles.push(win.centered(part));
    }
    tiles.extend(grid(&wins[splits..], a, gap, Grid::SpiralTail));
    tiles
}

// Justified rows and workspace bands share the same aspect-ratio packing.
// Vertical gaps shrink with the rows, horizontal gaps stay at their original size.
fn rows(wins: &[Window], area: Area, gap: f64, limit: f64) -> Vec<Tile> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut sum = 0.;
    for (i, win) in wins.iter().enumerate() {
        if i > start && (sum + win.aspect()) * limit + (i - start) as f64 * gap > area.w {
            lines.push((&wins[start..i], sum));
            start = i;
            sum = 0.;
        }
        sum += win.aspect();
    }
    lines.push((&wins[start..], sum));
    for (line, h) in &mut lines {
        *h = ((area.w - (line.len() - 1) as f64 * gap) / *h).min(limit);
    }
    let total = lines.iter().map(|(_, h)| h).sum::<f64>() + (lines.len() - 1) as f64 * gap;
    let scale = (area.h / total).min(1.);
    let mut y = area.y + (area.h - total * scale) / 2.;
    let mut tiles = Vec::with_capacity(wins.len());
    for (line, h) in lines {
        let h = h * scale;
        let width =
            line.iter().map(|w| w.aspect() * h).sum::<f64>() + (line.len() - 1) as f64 * gap;
        let mut x = area.x + (area.w - width) / 2.;
        for win in line {
            let w = win.aspect() * h;
            tiles.push(win.tile(x, y, w, h));
            x += w + gap;
        }
        y += h + gap * scale;
    }
    tiles
}

fn bands(wins: &[Window], outer: Area) -> Vec<Tile> {
    let gap = outer.gap().min(24.);
    let mut a = outer.inset(0.9, 0.9);
    let groups = wins.chunk_by(|a, b| a.workspace == b.workspace);
    let h = cell(a.h, groups.clone().count(), gap);
    let limit = h.min(a.h * 0.45).max(10.);
    let mut tiles = Vec::with_capacity(wins.len());
    for group in groups {
        tiles.extend(rows(group, Area { h, ..a }, gap, limit));
        a.y += h + gap;
    }
    tiles
}

fn masonry(wins: &[Window], outer: Area) -> Vec<Tile> {
    let gap = outer.gap();
    let area = outer.inset(0.9, 0.9);
    let mut tiles = Vec::with_capacity(wins.len());
    let mut pack = |count: usize, width: f64| {
        let mut heights = vec![0_f64; count];
        tiles.clear();
        let x = (outer.w - (width * count as f64 + gap * (count - 1) as f64)) / 2.;
        for win in wins {
            let (col, y) = heights
                .iter_mut()
                .enumerate()
                .min_by(|a, b| a.1.total_cmp(b.1))
                .unwrap();
            let h = win.height * (width / win.width);
            tiles.push(win.tile(x + col as f64 * (width + gap), *y, width, h));
            *y += h + gap;
        }
        let tallest = heights.into_iter().fold(0., f64::max);
        if tallest > 0. { tallest - gap } else { tallest }
    };
    for cols in 1..=wins.len() {
        let width = cell(area.w, cols, gap);
        let mut h = pack(cols, width);
        if h <= area.h || cols == wins.len() {
            if h > area.h {
                h = pack(cols, width * (area.h / h));
            }
            for tile in &mut tiles {
                tile.y += (outer.h - h) / 2.;
            }
            break;
        }
    }
    tiles
}

fn columnar(wins: &[Window], outer: Area) -> Vec<Tile> {
    let a = outer.inset(0.95, 0.9);
    let gap = (outer.w * 0.005).max(8.);
    let w = cell(a.w, wins.len(), gap).max(200.);
    let total = w * wins.len() as f64 + gap * (wins.len() - 1) as f64;
    let x = a.x + (a.w - total).max(0.) / 2.;
    wins.iter()
        .enumerate()
        .map(|(i, win)| {
            win.centered(Area {
                x: x + i as f64 * (w + gap),
                w,
                ..a
            })
        })
        .collect()
}

fn staggered(wins: &[Window], outer: Area) -> Vec<Tile> {
    let a = outer.inset(0.9, 0.9);
    let gap = (outer.w * 0.01).max(10.);
    let cols = (wins.len() as f64 * 1.5).sqrt().ceil() as usize;
    let rows = wins.len().div_ceil(cols);
    let w = (a.w - cols as f64 * gap) / (cols as f64 + 0.5);
    let h = (a.h - rows as f64 * gap) / rows as f64;
    let y = a.y + (a.h - (rows as f64 * h + (rows - 1) as f64 * gap)) / 2.;
    wins.iter()
        .enumerate()
        .map(|(i, win)| {
            let (row, col) = (i / cols, i % cols);
            let offset = if row % 2 == 1 { w / 2. } else { 0. };
            win.centered(Area {
                x: a.x + offset + col as f64 * (w + gap),
                y: y + row as f64 * (h + gap),
                w,
                h,
            })
        })
        .collect()
}

fn satellite(wins: &[Window], outer: Area) -> Vec<Tile> {
    let a = outer.inset(0.9, 0.9);
    let n = (wins.len() - 1) as f64;
    let divisor = (n / 6.).max(1.);
    let mut tiles = vec![wins[0].centered(a.inset(0.35, 0.35))];
    for (i, win) in wins[1..].iter().enumerate() {
        let angle = -PI / 2. + i as f64 * (TAU / n);
        let (w, h) = win.fit(a.w * 0.25 / divisor, a.h * 0.25 / divisor);
        tiles.push(win.tile(
            a.x + a.w / 2. + a.w * 0.4 * angle.cos() - w / 2.,
            a.y + a.h / 2. + a.h * 0.4 * angle.sin() - h / 2.,
            w,
            h,
        ));
    }
    tiles
}

fn vortex(wins: &[Window], outer: Area) -> Vec<Tile> {
    let a = outer.inset(0.9, 0.9);
    let radius = a.w.min(a.h) / 2.;
    let golden = PI * (3. - 5_f64.sqrt());
    wins.iter()
        .enumerate()
        .map(|(i, win)| {
            let t = i as f64 / (wins.len() - 1).max(1) as f64;
            let r = radius * 0.85 * t.sqrt();
            let angle = i as f64 * golden;
            let size = radius * (1. - t * 0.6);
            let (w, h) = win.fit(size, size);
            let mut tile = win.tile(
                outer.w / 2. + r * angle.cos() - w / 2.,
                outer.h / 2. + r * angle.sin() - h / 2.,
                w,
                h,
            );
            tile.rotation = angle.cos() * 8.;
            tile.z_index = wins.len() - i;
            tile
        })
        .collect()
}

pub fn worker() -> Result<()> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        let req: Request = serde_json::from_str(&line?)?;
        let revision = req.revision;
        let tiles = layout(req);
        serde_json::to_writer(
            &mut out,
            &serde_json::json!({"revision":revision,"tiles":tiles}),
        )?;
        writeln!(out)?;
        out.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(name: &str) -> Request {
        let windows = [3, 1, 3, 2, 2, 1, 3, 4]
            .into_iter()
            .enumerate()
            .map(|(index, workspace)| Window {
                index,
                workspace: Some(workspace),
                y: 0.,
                width: 800. + index as f64 * 50.,
                height: 600.,
                active: index == 4,
                fields: vec![format!("Window {index}"), "Editor".into()],
            })
            .collect();
        Request {
            revision: 1,
            layout: name.into(),
            width: 1600.,
            height: 900.,
            query: String::new(),
            windows,
        }
    }

    #[test]
    fn hyprview_layouts_preserve_order_aspect_and_focus() {
        for name in [
            "smartgrid",
            "justified",
            "bands",
            "masonry",
            "hero",
            "spiral",
            "satellite",
            "staggered",
            "columnar",
            "vortex",
        ] {
            let tiles = layout(request(name));
            let expected = if matches!(name, "hero" | "spiral" | "satellite") {
                [4, 1, 5, 3, 0, 2, 6, 7]
            } else {
                [1, 5, 3, 4, 0, 2, 6, 7]
            };
            assert_eq!(tiles.len(), expected.len());
            for (tile, index) in tiles.iter().zip(expected) {
                assert_eq!(tile.index, index, "{name}");
                assert!(
                    (tile.width / tile.height - (800. + index as f64 * 50.) / 600.).abs() < 1e-10
                );
                assert!(tile.x.is_finite() && tile.y.is_finite());
            }
            if name == "vortex" {
                assert_eq!(tiles[0].rotation, 8.);
                assert_eq!(tiles[0].z_index, 8);
            }
        }
    }

    #[test]
    fn hyprview_filters_before_packing_the_grid() {
        let mut req = request("smartgrid");
        req.windows[1].workspace = None;
        req.windows[5].y = -600.;
        req.query = "eDitor".into();
        assert_eq!(layout(req).len(), 6);
        let mut req = request("smartgrid");
        req.query = "WINDOW 0".into();
        let tiles = layout(req);
        assert_eq!(tiles.len(), 1);
        let tile = &tiles[0];
        assert_eq!(
            (tile.x, tile.y, tile.width, tile.height),
            (260., 45., 1080., 810.)
        );
        let mut req = request("hero");
        req.query = "no matches".into();
        assert!(layout(req).is_empty());
    }
}
