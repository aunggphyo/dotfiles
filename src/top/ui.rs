use super::{
    config::config_root,
    hardware::Power,
    metrics::percent,
    state::{App, Modal},
};
use crossterm::style::Colored;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Clear, Paragraph},
};
use std::collections::VecDeque;

pub struct Theme {
    pub text: Color,
    pub muted: Color,
    pub border: Color,
    pub accent: Color,
    pub green: Color,
    pub blue: Color,
    pub purple: Color,
    pub header: Color,
    pub warning: Color,
    pub error: Color,
    pub selection: Option<Color>,
    pub surface: Color,
}
impl Theme {
    pub fn load(mode: &str) -> Self {
        let shared = (mode == "arch")
            .then(|| {
                crate::desktop::system_theme(&config_root().join("waybar/style.css"))
                    .ok()
                    .or_else(|| {
                        crate::desktop::system_theme(
                            &crate::common::repo().join(".config/waybar/style.css"),
                        )
                        .ok()
                    })
            })
            .flatten()
            .unwrap_or_default();
        let color = |key: &str| {
            let argb = shared[key].as_str()?.strip_prefix('#')?;
            let rgb = u32::from_str_radix(argb, 16).ok()?;
            Some(Color::Rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8))
        };
        Self {
            text: color("text").unwrap_or(Color::Reset),
            muted: color("muted").unwrap_or(Color::Gray),
            border: blend(color("border"), color("muted"), 0.08)
                .or_else(|| color("border"))
                .unwrap_or(Color::DarkGray),
            accent: color("accent").unwrap_or(Color::Cyan),
            green: color("volume_green").unwrap_or(Color::Green),
            blue: color("volume_blue").unwrap_or(Color::Blue),
            purple: Color::Magenta,
            header: blend(color("surface"), color("muted"), 0.13).unwrap_or(Color::DarkGray),
            warning: color("volume_amber").unwrap_or(Color::Yellow),
            error: color("error").unwrap_or(Color::Red),
            selection: blend(color("hover"), color("volume_blue"), 0.09).or_else(|| color("hover")),
            surface: color("surface").unwrap_or(Color::Reset),
        }
    }
    fn load_color(&self, value: f64, base: Color) -> Color {
        if value >= 95. {
            self.error
        } else if value >= 85. {
            self.warning
        } else {
            base
        }
    }
}

fn blend(base: Option<Color>, tint: Option<Color>, amount: f64) -> Option<Color> {
    let Color::Rgb(r, g, b) = base? else {
        return None;
    };
    let Color::Rgb(tr, tg, tb) = tint? else {
        return None;
    };
    let mix = |a: u8, b: u8| (f64::from(a) * (1. - amount) + f64::from(b) * amount).round() as u8;
    Some(Color::Rgb(mix(r, tr), mix(g, tg), mix(b, tb)))
}

#[derive(Default)]
pub struct Hit {
    pub filter: Rect,
    pub columns: Vec<(Rect, &'static str)>,
    pub rows: Rect,
    pub disks: Rect,
    pub cpu: Rect,
}
fn row(r: Rect, i: u16) -> Rect {
    Rect::new(r.x, r.y.saturating_add(i), r.width, u16::from(i < r.height))
}
fn draw(f: &mut Frame, r: Rect, text: impl Into<Line<'static>>, color: Color) {
    if !r.is_empty() {
        f.render_widget(
            Paragraph::new(text.into()).style(Style::default().fg(color)),
            r,
        );
    }
}
fn clean(value: &str) -> String {
    value.chars().filter(|c| !c.is_control()).collect()
}
fn split(r: Rect, right: u16) -> (Rect, Rect) {
    let right = right.min(r.width);
    (
        Rect::new(r.x, r.y, r.width - right, r.height),
        Rect::new(r.right() - right, r.y, right, r.height),
    )
}
fn ends(
    f: &mut Frame,
    r: Rect,
    left: impl Into<Line<'static>>,
    right: impl Into<Line<'static>>,
    color: Color,
) {
    let left = left.into();
    let right = right.into();
    let min_left = (left.width() as u16).min(8);
    let gap = u16::from(left.width() > 0 && right.width() > 0);
    let (a, b) = split(
        r,
        (right.width() as u16).min(r.width.saturating_sub(min_left + gap)),
    );
    draw(
        f,
        Rect {
            width: a.width.saturating_sub(gap),
            ..a
        },
        left,
        color,
    );
    draw(f, b, right.right_aligned(), color);
}

fn ink(text: impl Into<std::borrow::Cow<'static, str>>, color: Color) -> Span<'static> {
    Span::styled(text, Style::default().fg(color))
}

fn inset(r: Rect) -> Rect {
    if r.width < 16 {
        r
    } else {
        Rect::new(r.x + 1, r.y, r.width - 2, r.height)
    }
}

fn hline(f: &mut Frame, r: Rect, theme: &Theme) {
    rule(f, r, None, theme);
}

fn rule(f: &mut Frame, r: Rect, junction: Option<(u16, char)>, theme: &Theme) {
    if r.is_empty() {
        return;
    }
    let symbols: String = (r.x..r.right())
        .map(|x| {
            junction
                .filter(|(column, _)| x == *column)
                .map_or('─', |(_, ch)| ch)
        })
        .collect();
    draw(f, r, symbols, theme.border);
}

fn split_column(r: Rect) -> u16 {
    r.x + (u32::from(r.width.saturating_sub(1)) * 55 / 100) as u16
}

fn columns(f: &mut Frame, r: Rect, theme: &Theme) -> (Rect, Rect) {
    let x = split_column(r);
    for y in r.y..r.bottom() {
        draw(f, Rect::new(x, y, 1, 1), "│", theme.border);
    }
    (
        Rect::new(r.x, r.y, x - r.x, r.height),
        Rect::new(x + 1, r.y, r.right() - x - 1, r.height),
    )
}

fn section(r: &mut Rect, height: u16) -> Rect {
    let height = height.min(r.height);
    let result = Rect::new(r.x, r.y, r.width, height);
    r.y += height;
    r.height -= height;
    result
}
fn bytes(value: u64) -> String {
    let mut n = value as f64;
    let mut unit = "B";
    for u in ["KiB", "MiB", "GiB", "TiB", "PiB"] {
        if n < 1024. {
            break;
        }
        n /= 1024.;
        unit = u;
    }
    if unit == "B" {
        format!("{n:.0} B")
    } else {
        format!("{n:.1} {unit}")
    }
}
fn short_bytes(value: u64) -> String {
    bytes(value)
        .replace(" B", "B")
        .replace(" KiB", "K")
        .replace(" MiB", "M")
        .replace(" GiB", "G")
        .replace(" TiB", "T")
        .replace(" PiB", "P")
}
fn time(seconds: u64) -> String {
    if seconds >= 86400 {
        format!("{}d {:02}h", seconds / 86400, seconds / 3600 % 24)
    } else {
        format!("{:02}h {:02}m", seconds / 3600, seconds / 60 % 60)
    }
}
const CORE_SEGMENTS: usize = 20;
const UTILIZATION_SEGMENTS: usize = 32;
const STORAGE_SEGMENTS: usize = 10;
const BATTERY_SEGMENTS: usize = 12;

// The glyph's side bearings supply the gap within each terminal cell.
const METER_SEGMENT: &str = "▪";

fn bar(
    value: f64,
    width: usize,
    max_segments: usize,
    color: Color,
    theme: &Theme,
) -> Vec<Span<'static>> {
    meter(
        value,
        width,
        max_segments,
        theme.load_color(value, color),
        theme,
    )
}

fn meter(
    value: f64,
    width: usize,
    max_segments: usize,
    active: Color,
    theme: &Theme,
) -> Vec<Span<'static>> {
    let segments = width.min(max_segments);
    let fill = value.clamp(0., 100.) / 100. * segments as f64;
    let full = fill as usize;
    let fraction = fill.fract();
    let inactive = blend(Some(theme.border), Some(theme.muted), 0.10).unwrap_or(theme.border);
    let mut spans = Vec::with_capacity(4);
    if full > 0 {
        spans.push(ink(METER_SEGMENT.repeat(full), active));
    }

    let partial = usize::from(fraction > 0.);
    if partial > 0 {
        // Represent the fractional segment without changing its silhouette.
        let span = match blend(Some(inactive), Some(active), fraction.clamp(0.18, 0.92)) {
            Some(color) => ink(METER_SEGMENT, color),
            None => ink(METER_SEGMENT, active).add_modifier(Modifier::DIM),
        };
        spans.push(span);
    }

    let empty = segments - full - partial;
    if empty > 0 {
        let mut span = ink(METER_SEGMENT.repeat(empty), inactive);
        if Colored::ansi_color_disabled_memoized() {
            span = span.add_modifier(Modifier::DIM);
        }
        spans.push(span);
    }
    if segments < width {
        spans.push(Span::raw(" ".repeat(width - segments)));
    }
    spans
}

fn bar_percent(
    value: f64,
    width: usize,
    max_segments: usize,
    color: Color,
    theme: &Theme,
) -> Vec<Span<'static>> {
    let mut spans = bar(value, width, max_segments, color, theme);
    spans.push(Span::raw(format!(" {value:>3.0}%")));
    spans
}

fn graph(
    f: &mut Frame,
    r: Rect,
    history: &VecDeque<f64>,
    scale: f64,
    color: Color,
    guide: Option<Color>,
) {
    const DOTS: [[u32; 4]; 2] = [[0x40, 4, 2, 1], [0x80, 32, 16, 8]];
    let cells = usize::from(r.width);
    let len = history.len().min(cells * 2);
    let pad = cells * 2 - len;
    let levels = usize::from(r.height) * 4;
    for y in 0..r.height {
        let base = usize::from(r.height - y - 1) * 4;
        let mut spans = Vec::new();
        let mut run = String::new();
        let mut last_color = color;
        for cell in 0..cells {
            let mut code = 0x2800;
            for (side, dots) in DOTS.iter().enumerate() {
                if let Some(index) = (cell * 2 + side).checked_sub(pad) {
                    let sample = history[history.len() - len + index];
                    let level = (sample / scale * levels as f64)
                        .ceil()
                        .clamp(0., levels as f64) as usize;
                    for dot in &dots[..level.saturating_sub(base).min(4)] {
                        code |= dot;
                    }
                }
            }
            let (symbol, fg) = if code != 0x2800 {
                (char::from_u32(code).unwrap(), color)
            } else if let Some(guide) = guide {
                (if cell % 2 == 0 { '·' } else { ' ' }, guide)
            } else {
                (' ', color)
            };
            if fg != last_color && !run.is_empty() {
                spans.push(ink(std::mem::take(&mut run), last_color));
            }
            run.push(symbol);
            last_color = fg;
        }
        spans.push(ink(run, last_color));
        draw(f, row(r, y), Line::from(spans), color);
    }
}

fn cpu(f: &mut Frame, mut r: Rect, app: &App, t: &Theme) {
    let data = &app.snapshot.cpu;
    let frequency = data
        .mhz
        .map(|v| format!(" · {:.2} GHz", v / 1000.))
        .unwrap_or_default();
    let header = section(&mut r, 1);
    let left = Line::from(vec![
        ink("CPU", t.green),
        ink(format!(" {}T{frequency}", data.cores.len()), t.muted),
    ]);
    let right = Line::from(vec![
        ink(
            format!("{:>5.1}%", data.usage),
            t.load_color(data.usage, t.green),
        ),
        Span::raw(
            app.temperature
                .map(|v| format!("  {v:>3.0}°C"))
                .unwrap_or_default(),
        ),
    ]);
    ends(f, header, left, right, t.text);

    let columns = if r.width >= 30 { 2 } else { 1 };
    let max_rows = if app.config.compact { 3 } else { 6 };
    let desired = data.cores.len().div_ceil(columns).min(max_rows);
    let graph_rows = if r.height as usize > desired + 1 {
        2
    } else {
        1
    };
    graph(
        f,
        section(&mut r, graph_rows),
        &app.cpu_history,
        100.,
        t.green,
        Some(t.border),
    );
    let core_rows = (r.height as usize).min(max_rows);
    let overflow = data.cores.len() > core_rows * columns;
    let visible = columns
        * core_rows.saturating_sub(usize::from(
            overflow && core_rows > 1 && r.height as usize <= core_rows,
        ));
    let offset = app
        .core_offset
        .min(data.cores.len().saturating_sub(visible));
    let divider = (r.width / columns as u16).saturating_sub(1);
    let digits = data.cores.len().saturating_sub(1).to_string().len().max(2);
    for (i, value) in data.cores.iter().enumerate().skip(offset).take(visible) {
        let logical = i - offset;
        let (x, width) = if columns == 1 {
            (r.x, r.width)
        } else if logical % columns == 0 {
            (r.x, divider)
        } else {
            (r.x + divider + 2, r.width.saturating_sub(divider + 2))
        };
        let rect = Rect::new(x, r.y + (logical / columns) as u16, width, 1);
        let mut spans = vec![ink(format!("{i:0digits$} "), t.muted)];
        spans.extend(bar_percent(
            *value,
            width.saturating_sub(digits as u16 + 6) as usize,
            CORE_SEGMENTS,
            t.green,
            t,
        ));
        draw(f, rect, Line::from(spans), t.text);
    }
    let displayed = (data.cores.len() - offset).min(visible);
    if overflow && displayed > 0 && displayed.div_ceil(columns) < r.height as usize {
        draw(
            f,
            row(r, displayed.div_ceil(columns) as u16),
            format!(
                "Cores {}–{} / {}  ← →",
                offset + 1,
                offset + displayed,
                data.cores.len()
            ),
            t.muted,
        );
    }
}

fn memory(f: &mut Frame, r: Rect, app: &App, t: &Theme) {
    let m = &app.snapshot.memory;
    ends(
        f,
        row(r, 0),
        "Memory",
        format!("{:>3.0}%", m.percent()),
        t.blue,
    );
    let ratio = |used, total| {
        let used = bytes(used);
        let total = bytes(total);
        let used = used
            .split_once(' ')
            .filter(|(_, unit)| {
                total
                    .split_once(' ')
                    .is_some_and(|(_, total_unit)| total_unit == *unit)
                    || used == "0 B"
            })
            .map_or(used.as_str(), |(amount, _)| amount);
        format!("{used} / {total}")
    };
    let values = [
        ("RAM", ratio(m.used(), m.total)),
        ("Cache", bytes(m.cache)),
        ("Swap", ratio(m.swap_used, m.swap_total)),
        ("Available", bytes(m.available)),
    ];
    let has_bar = r.height != 2;
    if has_bar {
        draw(
            f,
            row(r, 1),
            Line::from(bar(
                m.percent(),
                r.width as usize,
                UTILIZATION_SEGMENTS,
                t.blue,
                t,
            )),
            t.text,
        );
    }
    for (i, (name, value)) in values.into_iter().enumerate() {
        ends(
            f,
            row(r, i as u16 + 1 + u16::from(has_bar)),
            ink(name, t.muted),
            value,
            t.text,
        );
    }
}

fn selected_gpu(app: &App) -> Option<&super::hardware::Gpu> {
    app.gpus
        .get(app.gpu_index.min(app.gpus.len().saturating_sub(1)))
}

fn gpu_height(app: &App) -> u16 {
    selected_gpu(app).map_or(1, |g| {
        1 + u16::from(g.usage.is_some())
            + u16::from(g.used.zip(g.total).is_some())
            + u16::from(g.clock.is_some() || g.power.is_some())
    })
}

fn gpu(f: &mut Frame, mut r: Rect, app: &App, t: &Theme) {
    let Some(g) = selected_gpu(app) else {
        ends(
            f,
            row(r, 0),
            ink("GPU", t.purple),
            ink("Unavailable", t.muted),
            t.text,
        );
        return;
    };
    let index = app.gpu_index.min(app.gpus.len() - 1);
    let index_label = if app.gpus.len() > 1 {
        format!(" {}/{} ]", index + 1, app.gpus.len())
    } else {
        String::new()
    };
    let name = format!(
        " {}{index_label}{}",
        clean(&g.name),
        if g.engine_usage { " · engine" } else { "" }
    );
    let gauges = [
        g.usage
            .map(|v| ink(format!("{v:>3.0}%"), t.load_color(v, t.purple))),
        g.temperature.map(|v| Span::raw(format!("{v:.0}°C"))),
    ];
    let mut right = Vec::new();
    for span in gauges.into_iter().flatten() {
        if !right.is_empty() {
            right.push(Span::raw("  "));
        }
        right.push(span);
    }
    let vram = g.used.zip(g.total);
    if r.height == 1 && right.is_empty() {
        if let Some(clock) = g.clock {
            right.push(ink(format!("{clock:.0} MHz"), t.muted));
        }
    }
    if right.is_empty() && vram.is_none() && g.clock.is_none() && g.power.is_none() {
        right.push(ink("Unavailable", t.muted));
    }
    ends(
        f,
        section(&mut r, 1),
        Line::from(vec![ink("GPU", t.purple), Span::raw(name)]),
        Line::from(right),
        t.text,
    );
    if let Some(v) = g.usage {
        let track = section(&mut r, 1);
        draw(
            f,
            track,
            Line::from(bar(
                v,
                track.width as usize,
                UTILIZATION_SEGMENTS,
                t.purple,
                t,
            )),
            t.text,
        );
    }
    if let Some((used, total)) = vram {
        ends(
            f,
            section(&mut r, 1),
            ink("VRAM", t.muted),
            format!("{} / {}", bytes(used), bytes(total)),
            t.text,
        );
    }
    if g.clock.is_some() || g.power.is_some() {
        ends(
            f,
            section(&mut r, 1),
            g.clock.map(|v| format!("{v:.0} MHz")).unwrap_or_default(),
            g.power.map(|v| format!("{v:.1} W")).unwrap_or_default(),
            t.muted,
        );
    }
}

fn network(f: &mut Frame, r: Rect, app: &App, t: &Theme) {
    let Some(n) = app.network() else {
        ends(
            f,
            row(r, 0),
            ink("Network", t.blue),
            ink("Unavailable", t.muted),
            t.text,
        );
        return;
    };
    ends(
        f,
        row(r, 0),
        ink("Network", t.blue),
        format!(
            "{}{}",
            clean(&n.name),
            if n.active { "" } else { " (down)" }
        ),
        t.text,
    );
    let histories = app.net_history.get(&n.name);
    for (i, (symbol, speed, total, color)) in [
        ("↓", n.down, n.received, t.green),
        ("↑", n.up, n.sent, t.blue),
    ]
    .into_iter()
    .enumerate()
    {
        let y = if r.height >= 5 {
            1 + i as u16 * 2
        } else {
            1 + i as u16
        };
        ends(
            f,
            row(r, y),
            ink(format!("{symbol} {}/s", bytes(speed as u64)), color),
            bytes(total),
            t.text,
        );
        if let Some((down, up)) = histories.filter(|_| r.height >= 5) {
            let history = if i == 0 { down } else { up };
            let max = history.iter().fold(1024_f64, |max, value| max.max(*value));
            graph(f, row(r, y + 1), history, max, color, None);
        }
    }
}

fn storage(f: &mut Frame, r: Rect, app: &App, t: &Theme) {
    let disks = &app.storage.disks;
    let capacity = r.height.saturating_sub(3) as usize;
    let offset = app.disk_offset.min(disks.len().saturating_sub(capacity));
    let shown = (offset + capacity).min(disks.len());
    let heading = if shown < disks.len() || offset > 0 {
        format!("Storage {shown}/{}", disks.len())
    } else {
        "Storage".into()
    };
    let temp = app
        .storage
        .temperature
        .map(|v| format!("{v:.0}°C"))
        .unwrap_or_default();
    let device = clean(&app.storage.devices);
    let separator = if !device.is_empty() && !temp.is_empty() {
        " · "
    } else {
        ""
    };
    let room = usize::from(r.width).saturating_sub(heading.len() + 1);
    let device = if Line::from(device.as_str()).width() + separator.len() + temp.len() <= room {
        device.as_str()
    } else if device.starts_with("NVMe ") {
        "NVMe"
    } else {
        device.split_ascii_whitespace().next().unwrap_or_default()
    };
    ends(
        f,
        row(r, 0),
        ink(heading, t.blue),
        ink(format!("{device}{separator}{temp}"), t.muted),
        t.text,
    );
    let used_w = if r.width >= 33 { 9 } else { 7 };
    let bar_w = usize::from(r.width.saturating_sub(27)).min(STORAGE_SEGMENTS * 2 - 1);
    let fields = |r| {
        let (left, usage) = split(r, (bar_w + 6) as u16);
        let (left, free) = split(left, used_w);
        let (mount, used) = split(left, used_w);
        (mount, used, free, usage)
    };
    let (m, u, free, usage) = fields(row(r, 1));
    draw(f, m, "MOUNT", t.muted);
    for (area, label) in [(u, "USED"), (free, "FREE"), (usage, "USAGE")] {
        draw(f, area, Line::from(label).right_aligned(), t.muted);
    }
    let mut used_rows = 0;
    if disks.is_empty() && r.height >= 4 {
        draw(f, row(r, 2), "No local filesystems found", t.muted);
        used_rows = 1;
    }
    for (i, d) in disks.iter().skip(offset).take(capacity).enumerate() {
        let (m, u, free, usage) = fields(row(r, i as u16 + 2));
        draw(
            f,
            Rect {
                width: m.width.saturating_sub(1),
                ..m
            },
            clean(&d.mount),
            t.text,
        );
        for (area, value) in [(u, d.used), (free, d.free)] {
            draw(
                f,
                area,
                Line::from(short_bytes(value)).right_aligned(),
                t.text,
            );
        }
        let track_width = bar_w.min(STORAGE_SEGMENTS);
        let mut spans = vec![Span::raw(" ".repeat(bar_w - track_width + 1))];
        spans.extend(bar_percent(
            percent(d.used, d.used.saturating_add(d.free)),
            track_width,
            STORAGE_SEGMENTS,
            t.blue,
            t,
        ));
        draw(f, usage, Line::from(spans), t.text);
        used_rows += 1;
    }
    if r.height >= 3 {
        let (read, write) = app.storage.throughput.unzip();
        let rate = |value: Option<f64>| {
            value
                .map(|v| format!("{}/s", bytes(v as u64)))
                .unwrap_or_else(|| "N/A".into())
        };
        ends(
            f,
            row(r, used_rows + 2),
            ink(format!("R {}", rate(read)), t.green),
            ink(format!("W {}", rate(write)), t.blue),
            t.text,
        );
    }
}

fn power_status(p: &Power) -> (&'static str, &'static str) {
    match p.status.as_str() {
        "Charging" => ("Charging", "Charging"),
        "Discharging" => ("Discharging", "On battery"),
        "Full" => ("Fully charged", "Full"),
        "Not charging" if p.plugged_in => ("Plugged in · Not charging", "Plugged in"),
        "Not charging" => ("Not charging", "Idle"),
        "Mixed" => ("Mixed", "Mixed"),
        _ => ("Status N/A", "N/A"),
    }
}

fn power_estimate(p: &Power) -> Option<String> {
    let suffix = match p.status.as_str() {
        "Charging" => "to full",
        "Discharging" => "left",
        _ => return None,
    };
    let seconds = p.seconds.filter(|s| s.is_finite() && *s > 0.)? as u64;
    let hours = seconds / 3600;
    let minutes = seconds / 60 % 60;
    let duration = match hours {
        0 if minutes == 0 => "<1m".to_owned(),
        0 => format!("{minutes}m"),
        1..=99 => format!("{hours}h {minutes:02}m"),
        _ => format!("{}d", hours / 24),
    };
    Some(format!("{duration} {suffix}"))
}

fn power_profile(p: &Power, t: &Theme, nerd_font: bool) -> (Option<Span<'static>>, String, String) {
    let (icon, fallback, color, label, short) = match p.profile.as_str() {
        "performance" => ("", "↯", t.warning, "Performance", "Perf"),
        "balanced" => ("", "≈", t.blue, "Balanced", "Bal"),
        "power-saver" | "low-power" => ("", "♧", t.green, "Power Saver", "Saver"),
        "N/A" | "" => return (None, String::new(), String::new()),
        raw => {
            let mut label = clean(raw).replace('-', " ");
            if let Some(first) = label.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            let short = label.split_whitespace().next().unwrap_or("").to_owned();
            return (None, label, short);
        }
    };
    (
        Some(ink(if nerd_font { icon } else { fallback }, color)),
        label.into(),
        short.into(),
    )
}

fn power(f: &mut Frame, r: Rect, app: &App, t: &Theme) {
    if let Some(p) = &app.power {
        // The bundled Ghostty configuration uses JetBrainsMono Nerd Font.
        let nerd_font = std::env::var_os("TERM").is_some_and(|term| term == "xterm-ghostty");
        let (left, health) = power_lines(p, usize::from(r.width), t, nerd_font);
        ends(f, r, left, health, t.text);
    }
}

fn power_lines(
    p: &Power,
    width: usize,
    t: &Theme,
    nerd_font: bool,
) -> (Line<'static>, Line<'static>) {
    let value = p
        .percent
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(0., 100.));
    let battery_color = match value {
        None => t.muted,
        Some(_) if p.status == "Charging" => t.green,
        Some(v) if v <= 5. => t.error,
        Some(v) if v <= 15. => t.warning,
        Some(_) => t.text,
    };
    let (icon, fallback) = match p.status.as_str() {
        "Charging" => ("󰂄", "↯"),
        "Full" => ("󰁹", "■"),
        "Not charging" if p.plugged_in => ("", "≋"),
        _ => match value {
            Some(v) if v <= 15. => ("󰁺", "▫"),
            Some(v) if v >= 85. => ("󰁹", "▣"),
            Some(_) => ("󰁾", "▣"),
            None => ("󰂎", "▫"),
        },
    };
    let percent = value.map_or_else(|| " N/A".into(), |v| format!("{v:>3.0}%"));
    let (status, short_status) = power_status(p);
    let status_color = if status == "Status N/A" {
        t.muted
    } else {
        t.text
    };
    let estimate = power_estimate(p);
    let (profile_icon, profile, short_profile) = power_profile(p, t, nerd_font);
    let watts = p.watts.filter(|v| v.is_finite() && *v >= 0.);
    let health = p.health.filter(|v| v.is_finite() && *v > 0.).map(|v| {
        let color = if v < 60. {
            t.error
        } else if v < 80. {
            t.warning
        } else {
            t.green
        };
        Line::from(vec![
            ink("Health ", t.muted),
            ink(format!("{v:>3.0}%"), color),
        ])
    });

    // Tighten spacing first, then trade secondary readings for the battery
    // state and profile. Each candidate fits as a whole, including its glyphs.
    for (gap, track_width, show_health, show_watts, show_estimate, compact, show_heading) in [
        ("  ", BATTERY_SEGMENTS, true, true, true, false, true),
        (" ", BATTERY_SEGMENTS, true, true, true, false, true),
        (" ", BATTERY_SEGMENTS, false, true, true, false, true),
        (" ", BATTERY_SEGMENTS, false, false, true, false, true),
        (" ", 6, false, false, true, false, true),
        (" ", 0, false, false, true, false, true),
        (" ", 0, false, false, false, false, true),
        (" ", 0, false, false, false, true, true),
        (" ", 0, false, false, false, true, false),
    ] {
        let mut spans = Vec::new();
        if show_heading {
            spans.extend([Span::raw("Power"), Span::raw(gap)]);
        }
        spans.extend([
            ink(if nerd_font { icon } else { fallback }, battery_color),
            Span::raw(" "),
            ink(percent.clone(), battery_color),
        ]);
        if let Some(value) = value.filter(|_| track_width > 0) {
            spans.push(Span::raw(" "));
            spans.extend(meter(
                value,
                track_width,
                BATTERY_SEGMENTS,
                battery_color,
                t,
            ));
        }
        spans.push(Span::raw(gap));
        if let Some(estimate) = estimate.as_ref().filter(|_| show_estimate) {
            let status = format!("{status} · {estimate}");
            let padding = 26usize.saturating_sub(Span::raw(&status).width());
            spans.extend([Span::raw(status), Span::raw(" ".repeat(padding))]);
        } else {
            spans.push(ink(
                if compact { short_status } else { status },
                status_color,
            ));
        }
        let label = if compact { &short_profile } else { &profile };
        if !label.is_empty() {
            spans.extend([Span::raw(gap), ink("│", t.border), Span::raw(gap)]);
            if let Some(icon) = &profile_icon {
                spans.extend([icon.clone(), Span::raw(" ")]);
            }
            spans.push(Span::raw(label.clone()));
        }
        if let Some(watts) = watts.filter(|_| show_watts) {
            spans.extend([Span::raw(gap), ink(format!("{watts:>4.1} W"), t.muted)]);
        }
        let left = Line::from(spans);
        let right = health.as_ref().filter(|_| show_health);
        if left.width() + right.map_or(0, |line| line.width() + gap.len()) <= width {
            return (left, right.cloned().unwrap_or_default());
        }
    }

    let percent = if width < 4 {
        percent.trim_start()
    } else {
        &percent
    };
    let battery = ink(percent.to_owned(), battery_color);
    for tail in [
        format!(" {short_status} {short_profile}"),
        format!(" {short_status}"),
        String::new(),
    ] {
        let left = Line::from(vec![battery.clone(), ink(tail, status_color)]);
        if left.width() <= width {
            return (left, Line::default());
        }
    }
    (Line::default(), Line::default())
}

struct Shortcut {
    key: &'static str,
    label: &'static str,
    short: &'static str,
}

impl Shortcut {
    const fn new(key: &'static str, label: &'static str, short: &'static str) -> Self {
        Self { key, label, short }
    }
}

const NAVIGATION: [Shortcut; 4] = [
    Shortcut::new("↑↓", "Select", "Sel"),
    Shortcut::new("↵", "Expand", "Exp"),
    Shortcut::new("f", "Focus", "Focus"),
    Shortcut::new("/", "Filter", "Find"),
];
const SYSTEM: [Shortcut; 3] = [
    Shortcut::new("F2", "Setup", "Setup"),
    Shortcut::new("F9", "Kill", "Kill"),
    Shortcut::new("q", "Quit", "Quit"),
];

#[derive(Clone, Copy)]
enum HintLabels {
    Full,
    Short,
    Hidden,
}

fn keycap(key: &str, padded: bool, t: &Theme) -> Span<'static> {
    let color = if key == "F9" { t.error } else { t.accent };
    let key = if padded {
        format!(" {key} ")
    } else {
        key.to_owned()
    };
    ink(key, color).bg(t.selection.unwrap_or(t.header))
}

fn hint_group(
    keys: &[Shortcut],
    gap: &str,
    padded: bool,
    labels: HintLabels,
    t: &Theme,
) -> Line<'static> {
    let mut spans = Vec::new();
    for (i, hint) in keys.iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw(gap.to_owned()));
        }
        spans.push(keycap(hint.key, padded, t));
        let label = match labels {
            HintLabels::Full => hint.label,
            HintLabels::Short => hint.short,
            HintLabels::Hidden => continue,
        };
        spans.push(ink(format!(" {label}"), t.muted));
    }
    Line::from(spans)
}

fn shortcut_lines(width: usize, t: &Theme) -> (Line<'static>, Line<'static>) {
    for (gap, padded, labels, left_count, right_start) in [
        ("  ", true, HintLabels::Full, 4, 0),
        (" ", true, HintLabels::Full, 4, 0),
        (" ", false, HintLabels::Full, 4, 0),
        (" ", false, HintLabels::Short, 4, 0),
        (" ", true, HintLabels::Hidden, 4, 0),
        (" ", false, HintLabels::Hidden, 4, 0),
        (" ", false, HintLabels::Hidden, 3, 0),
        (" ", false, HintLabels::Hidden, 2, 0),
        (" ", false, HintLabels::Hidden, 1, 0),
        (" ", false, HintLabels::Hidden, 1, 1),
        (" ", false, HintLabels::Hidden, 1, 2),
        (" ", false, HintLabels::Hidden, 0, 2),
    ] {
        let left = hint_group(&NAVIGATION[..left_count], gap, padded, labels, t);
        let right = hint_group(&SYSTEM[right_start..], gap, padded, labels, t);
        if left.width() + right.width() + usize::from(left_count > 0) <= width {
            return (left, right);
        }
    }
    (Line::default(), Line::default())
}

fn shortcuts(f: &mut Frame, r: Rect, t: &Theme) {
    let (left, right) = shortcut_lines(usize::from(r.width), t);
    ends(f, r, left, right, t.text);
}

pub fn render(f: &mut Frame, app: &mut App, t: &Theme) -> Hit {
    let area = f.area();
    let mut hit = Hit::default();
    if area.is_empty() {
        return hit;
    }
    let footer_y = area.height - 1;
    let footer_rule = u16::from(area.height >= 6);
    shortcuts(f, inset(row(area, footer_y)), t);
    if footer_rule != 0 {
        hline(f, row(area, footer_y - 1), t);
    }
    let mut body = Rect {
        height: footer_y - footer_rule,
        ..area
    };
    let header = section(&mut body, 1);
    let c = &app.snapshot.cpu;
    let load = if area.width >= 58 {
        format!("{:.2} {:.2} {:.2}", c.load[0], c.load[1], c.load[2])
    } else {
        format!("{:.2}", c.load[0])
    };
    let header_left = Line::from(vec![
        ink("arch ", t.text).add_modifier(Modifier::BOLD),
        ink("top", t.blue).add_modifier(Modifier::BOLD),
    ]);
    ends(
        f,
        inset(header),
        header_left,
        Line::from(vec![
            ink(format!("UP {} · LOAD {load} ", time(c.uptime)), t.muted),
            ink("●", t.green),
        ]),
        t.text,
    );

    let processes = app.config.has("processes");
    let has_cpu = app.config.has("cpu");
    let has_ram = app.config.has("memory");
    let has_gpu = app.config.has("gpu");
    let has_disk = app.config.has("disk");
    let has_net = app.config.has("network");
    let wide = area.width >= 72;
    let upper_split = wide && has_cpu && (has_ram || has_gpu);
    let lower_split = wide && has_disk && has_net;
    let cpu_cols = if upper_split || area.width >= 32 {
        2
    } else {
        1
    };
    let core_cap = if app.config.compact { 3 } else { 6 };
    let core_count = c.cores.len().div_ceil(cpu_cols);
    let cpu_goal = if has_cpu {
        2 + core_count.min(core_cap) as u16 + u16::from(core_count > core_cap)
    } else {
        0
    };
    let ram_goal = if has_ram {
        if app.config.compact { 4 } else { 6 }
    } else {
        0
    };
    let gpu_goal = if has_gpu { gpu_height(app) } else { 0 };
    let right_goal = ram_goal + gpu_goal + u16::from(has_ram && has_gpu);
    let upper_goal = if upper_split {
        cpu_goal.max(right_goal)
    } else {
        cpu_goal + right_goal + u16::from(has_cpu && right_goal > 0)
    };
    let disk_limit = if app.config.compact { 3 } else { 5 };
    let disk_goal = if has_disk {
        app.storage.disks.len().clamp(1, disk_limit) as u16 + 3
    } else {
        0
    };
    let net_goal = if has_net {
        if app.network().is_some() { 5 } else { 1 }
    } else {
        0
    };
    let lower_goal = if lower_split {
        disk_goal.max(net_goal)
    } else {
        disk_goal + net_goal + u16::from(has_disk && has_net)
    };
    let header_rule = u16::from(body.height >= 5);
    // Reserve application rows before allocating space for any metric pane.
    let app_min = if processes {
        if app.config.compact { 9 } else { 5 }
    } else {
        0
    };
    let mut budget = body.height.saturating_sub(app_min + header_rule);
    let power_height = u16::from(app.config.has("power") && app.power.is_some() && budget >= 2);
    budget -= power_height * 2;
    // Each visible band owns one row for its closing rule. Keep the complete
    // five-row network view ahead of extra core and disk rows when possible.
    let (upper_height, lower_height) = if upper_goal > 0 && lower_goal > 0 && budget >= 7 {
        let upper_min = if upper_split {
            3
        } else {
            u16::from(has_cpu) * 3 + u16::from(has_ram) * 2 + u16::from(has_gpu)
        };
        let disk_min = u16::from(has_disk) * 4;
        let net_min = net_goal.min(3);
        let lower_min = if lower_split {
            disk_min.max(net_min)
        } else {
            disk_min + net_min
        };
        let available = budget - 2;
        let upper_min = upper_min.min(available.saturating_sub(lower_min)).max(1);
        let lower_height = lower_goal.min(available - upper_min);
        (
            upper_goal.min(budget.saturating_sub(lower_height + 2)),
            lower_height,
        )
    } else if upper_goal > 0 {
        (upper_goal.min(budget.saturating_sub(1)), 0)
    } else {
        (0, lower_goal.min(budget.saturating_sub(1)))
    };
    let upper_split = upper_split && upper_height > 0;
    let lower_split = lower_split && lower_height > 0;
    let x = split_column(area);
    let first_split = if upper_height > 0 {
        upper_split
    } else {
        lower_split
    };
    rule(
        f,
        section(&mut body, header_rule),
        first_split.then_some((x, '┬')),
        t,
    );

    if upper_height > 0 {
        let mut top = section(&mut body, upper_height);
        if upper_split {
            let (left, right) = columns(f, top, t);
            hit.cpu = left;
            cpu(f, inset(left), app, t);
            top = right;
        } else if has_cpu {
            let ram_min = if has_ram && top.height >= 6 {
                2
            } else {
                u16::from(has_ram)
            };
            let right_min = ram_min + u16::from(has_gpu);
            let height = if right_min == 0 {
                top.height
            } else {
                cpu_goal.min(top.height.saturating_sub(right_min)).max(1)
            };
            hit.cpu = section(&mut top, height);
            cpu(f, inset(hit.cpu), app, t);
            if top.height > right_min && right_min > 0 {
                hline(f, section(&mut top, 1), t);
            }
        }
        if has_ram {
            let shared = has_gpu && top.height >= if upper_split { 3 } else { 4 };
            let remaining = if shared {
                gpu_goal
                    .min(top.height.saturating_sub(1 + ram_goal.min(4)))
                    .max(1)
            } else {
                u16::from(has_gpu && top.height >= 2)
            };
            let height = (top.height.saturating_sub(remaining + u16::from(shared))).min(ram_goal);
            memory(f, inset(section(&mut top, height)), app, t);
            if shared {
                let separator = section(&mut top, 1);
                if upper_split {
                    rule(
                        f,
                        Rect::new(x, separator.y, separator.width + 1, 1),
                        Some((x, '├')),
                        t,
                    );
                } else {
                    hline(f, separator, t);
                }
            }
        }
        if has_gpu {
            gpu(f, inset(top), app, t);
        }
        let join = match (upper_split, lower_split) {
            (true, true) => Some((x, '┼')),
            (true, false) => Some((x, '┴')),
            (false, true) => Some((x, '┬')),
            _ => None,
        };
        rule(f, section(&mut body, 1), join, t);
    }
    if lower_height > 0 {
        let mut bottom = section(&mut body, lower_height);
        if lower_split {
            let (left, right) = columns(f, bottom, t);
            hit.disks = inset(left);
            storage(f, hit.disks, app, t);
            network(f, inset(right), app, t);
        } else {
            if has_disk {
                let rule_height = u16::from(has_net && bottom.height > disk_goal + net_goal);
                let net_height = if !has_net || bottom.height == 1 {
                    0
                } else if bottom.height >= 9 {
                    net_goal.min(bottom.height - 4 - rule_height)
                } else if bottom.height >= 7 {
                    net_goal.min(3)
                } else {
                    net_goal.min(bottom.height.saturating_sub(4).max(1))
                };
                let height = bottom.height - net_height - rule_height;
                hit.disks = inset(section(&mut bottom, height));
                storage(f, hit.disks, app, t);
                hline(f, section(&mut bottom, rule_height), t);
            }
            if has_net {
                network(f, inset(bottom), app, t);
            }
        }
        rule(f, section(&mut body, 1), lower_split.then_some((x, '┴')), t);
    }
    if power_height > 0 {
        power(f, inset(section(&mut body, 1)), app, t);
        hline(f, section(&mut body, 1), t);
    }
    if processes {
        applications(f, body, app, t, &mut hit);
    }
    if app.modal.is_some() {
        modal(f, area, app, t);
    }
    hit
}

fn applications(f: &mut Frame, mut body: Rect, app: &mut App, t: &Theme, hit: &mut Hit) {
    let title = inset(section(&mut body, 1));
    let fw = if title.width >= 58 {
        title.width.saturating_sub(38).clamp(20, 25)
    } else {
        (u32::from(title.width) * 2 / 5) as u16
    };
    let (title, filter) = split(title, fw);
    let heading = if !app.config.grouped {
        "Processes"
    } else if title.width < 37 {
        "Apps"
    } else {
        "Applications"
    };
    let tasks = app.snapshot.processes.len();
    let threads = app.snapshot.threads;
    let stats = if title.width < 30 {
        format!(" {tasks} · {threads}")
    } else {
        format!(" {tasks} tasks · {threads} threads")
    };
    draw(
        f,
        title,
        Line::from(vec![
            Span::styled(heading, Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(stats, Style::default().fg(t.muted)),
        ]),
        t.text,
    );
    if fw >= 6 {
        hit.filter = filter;
        let prefix = if fw >= 12 { "[ ⌕ " } else { "[ " };
        let suffix = if fw >= 12 { " / ]" } else { "]" };
        let inner = fw.saturating_sub((prefix.chars().count() + suffix.chars().count()) as u16);
        let (a, s) = split(filter, suffix.len() as u16);
        let (a, b) = (
            Rect::new(a.x, a.y, prefix.chars().count() as u16, a.height),
            Rect::new(a.x + prefix.chars().count() as u16, a.y, inner, a.height),
        );
        let edge = if app.filtering { t.accent } else { t.muted };
        let mut value = if app.filter.is_empty() && !app.filtering {
            "Filter".to_owned()
        } else {
            app.filter.clone()
        };
        while Line::from(value.as_str()).width() >= inner as usize && !value.is_empty() {
            let first = value.chars().next().unwrap().len_utf8();
            value.drain(..first);
        }
        draw(f, a, prefix, edge);
        draw(f, s, suffix, edge);
        let width = Line::from(value.as_str()).width() as u16;
        draw(
            f,
            b,
            value,
            if app.filter.is_empty() {
                t.muted
            } else {
                t.text
            },
        );
        if app.filtering && app.modal.is_none() && inner > 0 {
            f.set_cursor_position((b.x + width, b.y));
        }
    }
    let header = section(&mut body, 1);
    f.buffer_mut()
        .set_style(header, Style::default().bg(t.header));
    let header = inset(header);
    let mut spec = vec![
        ("pid", "PID", 8),
        ("cpu", "CPU%", 8),
        ("memory", "MEM", 9),
        ("threads", "THR", 6),
        ("workspace", "WS", 9),
    ];
    if header.width < 57 {
        spec.retain(|(key, _, _)| *key != "workspace");
    }
    if header.width < 44 {
        spec.retain(|(key, _, _)| *key != "threads");
    }
    if header.width < 29 {
        spec.retain(|(key, _, _)| *key != "memory");
    }
    if header.width < 18 {
        spec.retain(|(key, _, _)| *key != "pid");
    }
    if header.width < 10 {
        spec.clear();
    }
    let numeric: u16 = spec.iter().map(|(_, _, w)| w).sum();
    spec.insert(0, ("name", "NAME", header.width.saturating_sub(numeric)));
    let mut x = header.x;
    for &(key, label, width) in &spec {
        let cell = Rect::new(x, header.y, width, header.height);
        let sort = if app.config.sort == key {
            if app.config.descending {
                " ↓"
            } else {
                " ↑"
            }
        } else {
            ""
        };
        let color = match key {
            "cpu" => t.green,
            "memory" => t.blue,
            _ => t.muted,
        };
        let label = Line::from(vec![ink(label, color), ink(sort, t.accent)]);
        draw(
            f,
            cell,
            if key == "name" {
                label
            } else {
                label.right_aligned()
            },
            t.muted,
        );
        if key != "workspace" {
            hit.columns.push((cell, key));
        }
        x += width;
    }
    hit.rows = body;
    app.ensure_visible(body.height as usize);
    if app.rows.is_empty() {
        draw(
            f,
            row(body, 0),
            if app.snapshot.processes.is_empty() {
                "Collecting processes…"
            } else {
                "No matching processes"
            },
            t.muted,
        );
    }
    for (i, item) in app
        .rows
        .iter()
        .skip(app.offset)
        .take(body.height as usize)
        .enumerate()
    {
        let area = row(body, i as u16);
        let selected = app.offset + i == app.cursor;
        if selected {
            // The row background includes trailing space and every numeric cell.
            let style = if let Some(bg) = t.selection {
                Style::default().bg(bg)
            } else {
                Style::default().add_modifier(Modifier::REVERSED)
            };
            f.buffer_mut().set_style(area, style);
        }
        let icon = if item.group {
            if app.expanded(item.id) {
                "▾ "
            } else {
                "▸ "
            }
        } else if item.depth > 0 {
            "└ "
        } else {
            "  "
        };
        let suffix = if item.group {
            format!(" ({})", item.members.len())
        } else {
            String::new()
        };
        let name = format!(
            "{}{icon}{}",
            " ".repeat(item.depth.saturating_sub(1).min(8) * 2),
            clean(&item.name)
        );
        let mut x = inset(area).x;
        for &(key, _, width) in &spec {
            let cell = Rect::new(x, area.y, width, 1);
            if key == "name" {
                let color = if item.windows.iter().any(|w| w.focus_rank == 0) {
                    t.accent
                } else if item.service {
                    t.muted
                } else {
                    t.text
                };
                let suffix_width = Line::from(suffix.as_str()).width() as u16;
                let name_width = Line::from(name.as_str()).width() as u16;
                if suffix_width > 0
                    && name_width.saturating_add(suffix_width) > cell.width
                    && cell.width > suffix_width + 3
                {
                    let (left, right) = split(cell, suffix_width);
                    draw(f, left, name.clone(), color);
                    draw(f, right, suffix.clone(), t.muted);
                } else {
                    draw(
                        f,
                        cell,
                        Line::from(vec![ink(name.clone(), color), ink(suffix.clone(), t.muted)]),
                        t.text,
                    );
                }
            } else {
                let (value, color) = match key {
                    "pid" => (item.id.pid.to_string(), t.muted),
                    "cpu" => (format!("{:.1}", item.cpu), t.green),
                    "memory" => (short_bytes(item.memory), t.blue),
                    "threads" => (item.threads.to_string(), t.muted),
                    _ => (item.workspace(), t.muted),
                };
                draw(f, cell, Line::from(value).right_aligned(), color);
            }
            x += width;
        }
    }
}
pub const SETTINGS: &[&str] = &[
    "Refresh",
    "Compact",
    "Applications",
    "Sort",
    "Descending",
    "Interface",
    "Theme",
    "CPU",
    "Memory",
    "GPU",
    "Disk",
    "Network",
    "Process table",
    "Power",
];
fn modal(f: &mut Frame, area: Rect, app: &App, t: &Theme) {
    let (title, lines) = match app.modal.as_ref().unwrap() {
        Modal::Setup(index) => {
            let c = &app.config;
            let toggle = |name| if c.has(name) { "on" } else { "off" }.to_owned();
            let fields = [
                format!("{} ms", c.refresh),
                c.compact.to_string(),
                if c.grouped { "grouped" } else { "raw" }.into(),
                c.sort.clone(),
                c.descending.to_string(),
                if c.interface.is_empty() {
                    "auto".into()
                } else {
                    clean(&c.interface)
                },
                c.theme.clone(),
                toggle("cpu"),
                toggle("memory"),
                toggle("gpu"),
                toggle("disk"),
                toggle("network"),
                toggle("processes"),
                toggle("power"),
            ];
            let capacity = area.height.saturating_sub(4) as usize;
            let offset = index.saturating_sub(capacity.saturating_sub(1));
            let mut lines: Vec<_> = SETTINGS
                .iter()
                .zip(fields)
                .enumerate()
                .skip(offset)
                .take(capacity)
                .map(|(i, (name, value))| {
                    format!(
                        "{}  {name:<14} {value}",
                        if *index == i { "▸" } else { " " }
                    )
                })
                .collect();
            lines.push("↑↓ Select  Space Change  s Save  Esc Close".into());
            ("Setup", lines)
        }
        Modal::Kill { name, targets } => (
            "Terminate processes",
            vec![
                format!("Send SIGTERM to {}?", clean(name)),
                format!("{} processes selected", targets.len()),
                "y Terminate  Esc Cancel".into(),
            ],
        ),
        Modal::Details(id) => {
            let p = app.snapshot.processes.iter().find(|p| p.id == *id);
            let members = app
                .rows
                .iter()
                .find(|r| r.id == *id && r.group)
                .map(|r| r.members.as_slice())
                .unwrap_or_default();
            let windows: Vec<_> = app
                .windows
                .iter()
                .filter(|w| w.id == *id || members.contains(&w.id))
                .collect();
            let mut lines = if let Some(p) = p {
                vec![
                    format!("{}  PID {}  PPID {}", clean(&p.name), id.pid, p.parent),
                    format!(
                        "CPU {:.1}%  RSS {}  Threads {}  State {}",
                        p.cpu,
                        bytes(p.memory),
                        p.threads,
                        p.state
                    ),
                    if p.service {
                        "System service".into()
                    } else if windows.is_empty() {
                        "Background process".into()
                    } else {
                        "Windowed application".into()
                    },
                    clean(&p.executable),
                ]
            } else {
                vec!["Process exited".into()]
            };
            if !members.is_empty() {
                lines.push(format!("{} processes in group", members.len()));
            }
            for w in windows {
                lines.push(format!(
                    "WS {}  {}  {}",
                    w.workspace,
                    if w.floating { "Floating" } else { "Tiled" },
                    clean(&w.class)
                ));
            }
            lines.push("Esc Close".into());
            ("Process details", lines)
        }
        Modal::Message(message) => ("arch top", vec![clean(message), "Esc Close".into()]),
    };
    let width = area.width.min(62);
    let height = (lines.len() as u16 + 2).min(area.height);
    let r = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    f.render_widget(Clear, r);
    f.buffer_mut().set_style(r, Style::default().bg(t.surface));
    draw(f, row(r, 0), title, t.accent);
    hline(f, row(r, 1), t);
    for (i, line) in lines.into_iter().enumerate() {
        draw(f, row(r, i as u16 + 2), line, t.text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::top::config::Config;
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn segmented_meters_fit_the_track_and_keep_fractional_fill() {
        let t = Theme::load("terminal");
        let active = Color::Rgb(128, 180, 230);
        for (width, limit, capacity) in [
            (8, STORAGE_SEGMENTS, 8),
            (19, STORAGE_SEGMENTS, 10),
            (12, BATTERY_SEGMENTS, 12),
            (16, CORE_SEGMENTS, 16),
            (39, CORE_SEGMENTS, 20),
            (25, UTILIZATION_SEGMENTS, 25),
            (63, UTILIZATION_SEGMENTS, 32),
        ] {
            for percentage in [0., 1., 5., 25., 50., 75., 99., 100.] {
                let spans = meter(percentage, width, limit, active, &t);
                assert_eq!(spans.iter().map(Span::width).sum::<usize>(), width);
                assert!(spans.iter().all(|span| span.style.bg.is_none()));
                let blocks = spans
                    .iter()
                    .map(|span| span.content.matches(METER_SEGMENT).count())
                    .sum::<usize>();
                assert_eq!(blocks, capacity);
                let full = spans.iter().filter(|span| {
                    span.style.fg == Some(active)
                        && !span.style.add_modifier.contains(Modifier::DIM)
                });
                let expected = percentage * capacity as f64 / 100.;
                assert_eq!(full.map(Span::width).sum::<usize>(), expected as usize);
                let partial = spans.iter().filter(|span| {
                    span.style.fg == Some(active) && span.style.add_modifier.contains(Modifier::DIM)
                });
                assert_eq!(partial.count(), usize::from(expected.fract() > 0.));
                let value = Line::from(bar_percent(percentage, width, limit, t.blue, &t));
                assert_eq!(value.width(), width + 5);
            }
        }
    }

    #[test]
    fn power_keeps_fractional_fill_and_stable_battery_fields() {
        let t = Theme::load("terminal");
        let mut p = Power {
            status: "Charging".into(),
            profile: "performance".into(),
            seconds: Some(420.),
            watts: Some(6.8),
            health: Some(94.),
            ..Power::default()
        };
        let mut status_column = None;
        for (value, full) in [(9., 1), (98., 11), (99., 11), (100., 12)] {
            p.percent = Some(value);
            let (line, health) = power_lines(&p, 110, &t, true);
            let text = line.to_string();
            let filled = line
                .spans
                .iter()
                .filter(|span| {
                    span.style.fg == Some(t.green)
                        && !span.style.add_modifier.contains(Modifier::DIM)
                })
                .map(|span| span.content.matches(METER_SEGMENT).count())
                .sum::<usize>();
            assert_eq!(filled, full);
            assert!(text.contains("Charging · 7m to full"));
            let column = Span::raw(text.split("Charging").next().unwrap()).width();
            assert_eq!(*status_column.get_or_insert(column), column);
            assert_eq!(health.to_string(), "Health  94%");
            assert_eq!(line.spans[2].style.fg, Some(t.green));
        }
        p.status = "Discharging".into();
        p.seconds = None;
        p.percent = Some(4.);
        let (line, _) = power_lines(&p, 80, &t, false);
        assert_eq!(line.spans[2].style.fg, Some(t.error));
        assert!(line.to_string().contains("Discharging"));
        assert!(!line.to_string().contains("left"));
        p.status = "Not charging".into();
        assert_eq!(power_status(&p).0, "Not charging");
        p.plugged_in = true;
        assert_eq!(power_status(&p).0, "Plugged in · Not charging");
    }

    #[test]
    fn power_and_shortcut_groups_fit_without_splitting_cells() {
        let t = Theme::load("terminal");
        let p = Power {
            status: "Discharging".into(),
            profile: "power-saver".into(),
            percent: Some(53.),
            seconds: Some(3. * 3600. + 24. * 60.),
            health: Some(99.),
            ..Power::default()
        };
        for width in 1..=120 {
            let (left, right) = shortcut_lines(width, &t);
            assert!(left.width() + right.width() + usize::from(left.width() > 0) <= width);
            assert!(right.to_string().contains('q'));
            let (left, right) = power_lines(&p, width, &t, true);
            assert!(left.width() + right.width() + usize::from(right.width() > 0) <= width);
            if width >= 31 {
                assert!(left.to_string().contains("53%"));
                assert!(left.to_string().contains("Saver"));
            }
        }
        let (left, right) = shortcut_lines(110, &t);
        assert_eq!(
            left.to_string(),
            " ↑↓  Select   ↵  Expand   f  Focus   /  Filter"
        );
        assert_eq!(right.to_string(), " F2  Setup   F9  Kill   q  Quit");
        let kill = right
            .spans
            .iter()
            .find(|span| span.content == " F9 ")
            .unwrap();
        assert_eq!(kill.style.fg, Some(t.error));
        assert_eq!(kill.style.bg, Some(t.selection.unwrap_or(t.header)));
        assert_eq!(
            right
                .spans
                .iter()
                .filter(|span| span.style.fg == Some(t.error))
                .count(),
            1
        );
    }

    #[test]
    fn wide_rules_connect_and_two_disks_share_the_five_row_network_band() {
        use crate::top::metrics::{Disk, Network};

        let mut app = App::new(Config::default());
        app.snapshot.cpu.cores = vec![0.; 12];
        app.snapshot.networks.push(Network {
            name: "test0".into(),
            active: true,
            ..Network::default()
        });
        app.storage.disks.extend([
            Disk {
                mount: "/".into(),
                used: 1,
                free: 2,
            },
            Disk {
                mount: "/boot".into(),
                used: 1,
                free: 3,
            },
        ]);
        let mut terminal = Terminal::new(TestBackend::new(120, 36)).unwrap();
        let mut hit = Hit::default();
        terminal
            .draw(|frame| {
                hit = render(frame, &mut app, &Theme::load("terminal"));
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let divider = split_column(buffer.area);
        let disk_top = hit.disks.y;
        assert_eq!(hit.disks.height, 5);
        for (y, symbol) in [(1, "┬"), (8, "├"), (disk_top - 1, "┼"), (disk_top + 5, "┴")] {
            assert_eq!(buffer[(divider, y)].symbol(), symbol);
            assert_eq!(buffer[(119, y)].symbol(), "─");
            if symbol != "├" {
                assert_eq!(buffer[(0, y)].symbol(), "─");
            }
        }
        assert!((disk_top..disk_top + 5).all(|y| buffer[(divider, y)].symbol() == "│"));
        assert_eq!(buffer[(1, disk_top + 4)].symbol(), "R");
        assert_eq!(buffer[(divider + 2, disk_top + 1)].symbol(), "↓");
        assert_eq!(buffer[(divider + 2, disk_top + 3)].symbol(), "↑");
        assert_eq!(buffer[(0, 34)].symbol(), "─");
        assert_eq!(buffer[(119, 34)].symbol(), "─");
    }

    #[test]
    fn narrow_layout_keeps_filter_processes_and_footer_accessible() {
        let mut app = App::new(Config::default());
        app.filtering = true;
        app.filter = "日本語と長い検索文字列".into();
        for (width, height) in [(120, 36), (80, 24), (52, 20), (32, 10), (12, 5), (1, 1)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            let mut hit = Hit::default();
            terminal
                .draw(|frame| {
                    hit = render(frame, &mut app, &Theme::load("terminal"));
                })
                .unwrap();
            if width >= 32 {
                assert_eq!(hit.rows.bottom(), height - 2);
                assert!(hit.rows.height >= 3);
                assert!(hit.filter.width >= 12);
                assert!(hit.columns.iter().all(|(r, _)| r.right() <= width));
            }
        }
    }
}
