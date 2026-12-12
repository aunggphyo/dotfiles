use super::{
    config::config_root,
    metrics::percent,
    state::{App, Modal},
};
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
                crate::desktop::system_theme(&config_root().join("hypr/waybar/style.css"))
                    .ok()
                    .or_else(|| {
                        crate::desktop::system_theme(
                            &crate::common::repo().join(".config/hypr/waybar/style.css"),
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
fn bar(
    value: f64,
    width: usize,
    color: Color,
    theme: &Theme,
    segmented: bool,
) -> Vec<Span<'static>> {
    if width == 0 {
        return Vec::new();
    }
    let active = theme.load_color(value, color);
    let amount = value.clamp(0., 100.) * width as f64 / 100.;
    let steps = (amount * 2.).round() as usize;
    let full = steps / 2;
    let mut spans = vec![ink(if segmented { "╍" } else { "━" }.repeat(full), active)];
    let partial = if steps % 2 != 0 {
        spans.push(ink("╸", active));
        1
    } else if steps == 0 && amount > 0. {
        // Smaller than a visible half cell. A dim dot marks nonzero activity
        // without promoting it to a half or full segment.
        spans.push(ink("⠂", active).add_modifier(Modifier::DIM));
        1
    } else {
        0
    };
    spans.push(ink(
        if segmented { "╌" } else { "─" }.repeat(width - full - partial),
        theme.border,
    ));
    spans
}

fn bar_percent(
    value: f64,
    width: usize,
    color: Color,
    theme: &Theme,
    segmented: bool,
) -> Vec<Span<'static>> {
    let mut spans = bar(value, width, color, theme, segmented);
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
            t.green,
            t,
            true,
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
            Line::from(bar(m.percent(), r.width as usize, t.blue, t, true)),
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
            Line::from(bar(v, track.width as usize, t.purple, t, true)),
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
    let bar_w = r.width.saturating_sub(27).min(8) as usize;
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
        let mut spans = vec![Span::raw(" ")];
        spans.extend(bar_percent(
            percent(d.used, d.used.saturating_add(d.free)),
            bar_w,
            t.blue,
            t,
            false,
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

fn power(f: &mut Frame, r: Rect, app: &App, t: &Theme) {
    let Some(p) = &app.power else {
        return;
    };
    let mut spans = vec![Span::raw("Power")];
    if let Some(value) = p.percent {
        let color = if p.status == "Discharging" && value <= 15. {
            t.warning
        } else {
            t.green
        };
        spans.push(ink(format!(" {value:.0}%"), color));
    }
    if !p.status.is_empty() {
        spans.push(Span::raw(format!("  {}", clean(&p.status))));
    }
    let mut profile = clean(&p.profile);
    if let Some(first) = profile.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    spans.push(Span::raw(format!("  {profile}")));
    if let Some(w) = p.watts {
        spans.push(Span::raw(format!("  {w:.1} W")));
    }
    if let Some(s) = p.seconds {
        let seconds = s as u64;
        let hours = seconds / 3600;
        let minutes = (seconds / 60) % 60;
        let duration = if hours == 0 {
            format!("{minutes}m")
        } else {
            format!("{hours}h {minutes:02}m")
        };
        let suffix = if p.status == "Charging" {
            "to full"
        } else {
            "left"
        };
        spans.push(Span::raw(format!("  {duration} {suffix}")));
    }
    let health = p
        .health
        .map(|h| format!("Health {h:.0}%"))
        .unwrap_or_default();
    let mut remaining = usize::from(r.width).saturating_sub(health.len() + 1);
    let spans = spans
        .into_iter()
        .filter(|span| {
            if span.width() > remaining {
                return false;
            }
            remaining -= span.width();
            true
        })
        .collect::<Vec<_>>();
    ends(f, r, Line::from(spans), health, t.text);
}

fn shortcuts(f: &mut Frame, r: Rect, t: &Theme) {
    let keys = [
        ("↑↓", "Select"),
        ("↵", "Expand"),
        ("f", "Focus"),
        ("/", "Filter"),
        ("F2", "Setup"),
        ("F9", "Kill"),
        ("q", "Quit"),
    ];
    let full = keys
        .iter()
        .map(|(key, label)| Line::from(*key).width() + label.len() + 1)
        .sum::<usize>()
        + (keys.len() - 1) * 2;
    let width = usize::from(r.width);
    let spans = if width >= full - (keys.len() - 1) {
        let gap = if width >= full { "  " } else { " " };
        keys.into_iter()
            .enumerate()
            .flat_map(|(i, (key, label))| {
                [
                    ink(
                        if i == 0 {
                            key.to_owned()
                        } else {
                            format!("{gap}{key}")
                        },
                        t.accent,
                    ),
                    ink(format!(" {label}"), t.muted),
                ]
            })
            .collect::<Vec<_>>()
    } else if width >= 24 {
        keys.into_iter()
            .enumerate()
            .map(|(i, (key, _))| {
                ink(
                    if i == 0 {
                        key.to_owned()
                    } else {
                        format!("  {key}")
                    },
                    t.accent,
                )
            })
            .chain(std::iter::once(ink(" Quit", t.muted)))
            .collect()
    } else {
        vec![ink("↑↓  q", t.accent), ink(" Quit", t.muted)]
    };
    draw(f, r, Line::from(spans), t.text);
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
