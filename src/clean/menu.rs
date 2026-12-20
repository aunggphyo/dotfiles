//! Use the desktop's existing fuzzy finder. Only known rows can become cleanup scopes.
use super::{
    CATEGORIES, Category, Options, PACKAGE_CACHES, Result, Row, Status, fail, manager_categories,
    scan,
};
use rattles::presets::braille::dots;
use std::{
    fs::File,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

fn size(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    for unit in ["KiB", "MiB", "GiB", "TiB", "PiB", "EiB"] {
        value /= 1024.0;
        if value < 1024.0 {
            return format!("{value:.1} {unit}");
        }
    }
    unreachable!()
}

fn estimate(row: &Row) -> String {
    if row.status == Status::Unavailable {
        return "-".into();
    }
    if row.error.is_some() || row.status == Status::Failed {
        return "Unknown".into();
    }
    row.bytes.map(size).unwrap_or_else(|| "Unknown".into())
}

fn choices() -> Vec<(&'static str, &'static str)> {
    let mut choices = vec![
        ("Build artifacts", "--build"),
        ("Package caches", "--package-caches"),
        ("User backups", "--backups"),
    ];
    for category in manager_categories().chain(CATEGORIES) {
        if category.no_store().is_none() {
            choices.push((category.details().0, category.flag()));
        }
    }
    choices.sort_by_key(|(_, flag)| match group(flag) {
        "Packages" => 0,
        "Build" => 1,
        _ => 2,
    });
    choices
}

type Snapshot = (Vec<Row>, super::Plans, super::manager::Measurements);

fn cache_options() -> Options {
    Options {
        categories: manager_categories().chain([Category::Cache]).collect(),
        ..Options::default()
    }
}

fn total(snapshot: &Snapshot, ids: &[Category], extra: bool) -> String {
    let rows: Vec<_> = snapshot
        .0
        .iter()
        .filter(|row| ids.contains(&row.id))
        .collect();
    let (bytes, unknown) = snapshot.2.estimate(&rows);
    let partial = extra || unknown || rows.iter().any(|row| row.error.is_some());
    match (bytes, partial) {
        (0, true) => "Unknown".into(),
        (_, true) => format!("≥ {}", size(bytes)),
        _ => size(bytes),
    }
}

fn amount(snapshot: Option<&Snapshot>, flag: &str, frame: &str) -> String {
    if flag == "--package-caches" {
        return snapshot.map_or_else(|| frame.into(), |s| total(s, PACKAGE_CACHES, false));
    }
    if flag == Category::Cache.flag() || manager_categories().any(|id| id.flag() == flag) {
        return snapshot
            .and_then(|s| s.0.iter().find(|row| row.id.flag() == flag))
            .map(estimate)
            .unwrap_or_else(|| frame.into());
    }
    "—".into()
}

// Keep the machine-readable diagnostic independent of terminal styling.
pub(crate) fn print_sizes() -> Result<()> {
    let snapshot = scan(&cache_options(), &|| false);
    let mut output = std::io::stdout().lock();
    for (label, flag) in choices() {
        writeln!(output, "{label}\t{}", amount(Some(&snapshot), flag, ""))?;
    }
    Ok(())
}

fn group(flag: &str) -> &'static str {
    if flag == "--package-caches" || PACKAGE_CACHES.iter().any(|id| id.flag() == flag) {
        "Packages"
    } else if flag == "--build"
        || manager_categories().any(|id| id.flag() == flag && id != Category::Thumbnails)
    {
        "Build"
    } else {
        "System & History"
    }
}

fn dimensions() -> (usize, usize) {
    rustix::termios::tcgetwinsize(std::io::stdout())
        .ok()
        .filter(|s| s.ws_col > 0 && s.ws_row > 0)
        .map_or((80, 24), |s| (s.ws_col.into(), s.ws_row.into()))
}

fn fit(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.into();
    }
    if width == 0 {
        return String::new();
    }
    text.chars().take(width - 1).chain(['…']).collect()
}

fn columns(left: &str, right: &str, width: usize) -> String {
    let right = fit(right, width.saturating_sub(5));
    let space = width.saturating_sub(right.chars().count());
    let left = fit(left, space.saturating_sub(1));
    format!("{left:space$}\x1b[2m{right}\x1b[22m")
}

// fzf draws the rules at terminal width. Only the content is inset.
const PAD: &str = "  ";
// Only override the glyph foreground. The checkmark shows the row background.
const EMPTY_BOX: char = '\u{f0131}';
const CHECKED_BOX: char = '\u{f0132}';

fn content_width(cols: usize) -> usize {
    cols.saturating_sub(2 * PAD.len())
}

fn shortcuts(width: usize) -> String {
    let keys = [
        ("↑↓", "Move"),
        ("Space", "Select"),
        ("Tab", "All"),
        ("Esc", "Back"),
    ];
    let mut left = String::new();
    let mut used = 0;
    // Shorten the hints before dropping the primary action on narrow screens.
    let action = if width >= 26 { "Preview ↵" } else { "↵" };
    let action_width = action.chars().count();
    let labels = width >= 47;
    let gap = if width >= 51 || (30..47).contains(&width) {
        "  "
    } else {
        " "
    };
    for (key, label) in keys {
        let hint = if labels {
            format!(" {label}")
        } else {
            String::new()
        };
        let space = if used == 0 { "" } else { gap };
        let len = space.len() + key.chars().count() + hint.len();
        if used + len + action_width + 1 > width {
            break;
        }
        left.push_str(&format!(
            "{space}\x1b[40m{key}\x1b[49m\x1b[2m{hint}\x1b[22m"
        ));
        used += len;
    }
    let fill = width.saturating_sub(used + action_width);
    format!("{PAD}{left}{:fill$}\x1b[1m{action}\x1b[22m", "")
}

fn footer(width: usize, selected: &[&str], snapshot: Option<&Snapshot>, frame: &str) -> String {
    let mut ids = Vec::new();
    let mut extra = false;
    for &flag in selected {
        if flag == "--package-caches" {
            ids.extend(PACKAGE_CACHES);
        } else if let Some(id) = manager_categories()
            .chain([Category::Cache])
            .find(|id| id.flag() == flag)
        {
            ids.push(id);
        } else {
            extra = true;
        }
    }
    let bytes = if selected.is_empty() {
        size(0)
    } else if ids.is_empty() {
        "—".into()
    } else {
        snapshot.map_or_else(|| frame.into(), |s| total(s, &ids, extra))
    };
    let count = if width >= 23 {
        format!("{} selected", selected.len())
    } else {
        selected.len().to_string()
    };
    format!(
        "{PAD}{}\n{}",
        columns(&count, &bytes, width),
        shortcuts(width)
    )
}

fn rows(width: usize, selected: &[&str], snapshot: Option<&Snapshot>, frame: &str) -> String {
    let mut result = String::new();
    let mut previous = "";
    for (label, flag) in choices() {
        let section = group(flag);
        // fzf highlights a whole record. A heading must have its own identity
        // and must never contain a selectable flag or a checkbox.
        if section != previous {
            result.push_str(&format!(
                "section:{section}\t{PAD}\x1b[2m{}\x1b[22m\0",
                fit(section, width)
            ));
            previous = section;
        }
        result.push_str(flag);
        result.push('\t');
        let (mark, shade) = if selected.contains(&flag) {
            (CHECKED_BOX, 189)
        } else {
            (EMPTY_BOX, 119)
        };
        let label = if flag == "--shell" && width < 35 {
            "Shell duplicates"
        } else if flag == "--shell" {
            "Shell history · duplicates only"
        } else {
            label
        };
        let bytes = fit(&amount(snapshot, flag, frame), width.saturating_sub(7));
        let space = width.saturating_sub(bytes.chars().count() + 3);
        let label = fit(label, space);
        result.push_str(&format!(
            "{PAD}\x1b[38;2;{shade};{shade};{shade}m{mark}\x1b[39m {label:space$}\t\x1b[2m{bytes}\x1b[22m"
        ));
        result.push('\0');
    }
    result
}

fn header(width: usize) -> String {
    let count = choices().len();
    let right = if width >= 22 {
        format!("{count} targets")
    } else {
        count.to_string()
    };
    format!("{PAD}{}", columns("arch clean", &right, width))
}

fn fifo(dir: &Path, name: &str) -> Result<File> {
    let path = dir.join(name);
    rustix::fs::mkfifoat(
        rustix::fs::CWD,
        &path,
        rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR,
    )?;
    Ok(File::options().read(true).write(true).open(path)?)
}

// Keep one spinner for all pending sizes. Input events reuse the current
// frame so navigating or selecting never advances the animation.
fn updates(
    dir: &Path,
    events: File,
    mut replies: File,
    scan: std::sync::mpsc::Receiver<Snapshot>,
) -> std::io::Result<(Vec<String>, Option<Snapshot>)> {
    let mut spinner = dots().into_ticked();
    let mut cached = None;
    let mut selected = Vec::new();
    let mut last_view = String::new();
    let mut last_width = 0;
    let choices = choices();
    for line in BufReader::new(events).lines() {
        let line = line?;
        if line == "stop" {
            break;
        }
        if let Ok(result) = scan.try_recv() {
            cached = Some(result);
        }
        let mut parts = line.split_whitespace();
        let width = content_width(
            parts
                .next()
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(80),
        );
        let _height = parts.next();
        let action = parts.next();
        if action == Some("tick") && cached.is_none() {
            spinner.tick();
        }
        let frame = spinner.current_frame();
        for flag in parts {
            let Some(&(_, flag)) = choices.iter().find(|(_, key)| *key == flag) else {
                continue;
            };
            if action == Some("toggle") && selected.contains(&flag) {
                selected.retain(|item| *item != flag);
            } else if !selected.contains(&flag) {
                selected.push(flag);
            }
        }
        let view = rows(width, &selected, cached.as_ref(), frame);
        if view == last_view {
            writeln!(replies, "ignore")?;
            continue;
        }
        // A rapid second toggle can arrive while fzf is reading the previous view.
        std::fs::write(dir.join("next"), &view)?;
        std::fs::rename(dir.join("next"), dir.join("rows"))?;
        last_view = view;
        if width != last_width {
            write!(replies, "change-header({})+", header(width))?;
            last_width = width;
        }
        let footer = footer(width, &selected, cached.as_ref(), frame).replace('\n', "\\n");
        writeln!(
            replies,
            r#"change-footer({footer})+reload-sync(cat "$ARCH_MENU/rows")"#
        )?;
    }
    Ok((
        selected.into_iter().map(str::to_owned).collect(),
        cached.or_else(|| scan.try_recv().ok()),
    ))
}

pub(super) fn select() -> Result<(Vec<String>, Option<Snapshot>)> {
    let dir = tempfile::tempdir()?;
    let events = fifo(dir.path(), "events")?;
    let mut stop = events.try_clone()?;
    let replies = fifo(dir.path(), "replies")?;
    // Keep a reader open even if the scan finishes before fzf starts its listener.
    let ready_pipe = fifo(dir.path(), "ready")?;
    let mut ready = ready_pipe.try_clone()?;
    // Serialize tiny update requests through private session pipes. No subprocess
    // runs the scanner again when moving the cursor or changing the filter.
    let bind = |key: &str, message: &str| {
        format!(
            r#"--bind={key}:transform:echo "$FZF_COLUMNS $FZF_LINES" {message} > "$ARCH_MENU/events"; IFS= read -r reply < "$ARCH_MENU/replies" && printf '%b' "$reply""#
        )
    };
    let (cols, _) = dimensions();
    let width = content_width(cols);
    let spinner = dots();
    let tick = format!("every({})", spinner.interval().as_secs_f64());
    let mut child = Command::new("fzf")
        .env_remove("FZF_DEFAULT_OPTS")
        .env_remove("FZF_DEFAULT_OPTS_FILE")
        .env("ARCH_MENU", dir.path())
        // Raw mode keeps non-matching headings visible. Only checkbox rows
        // match the fixed query, so fzf maps movement and Tab to targets.
        .arg(format!("--query={EMPTY_BOX} | {CHECKED_BOX}"))
        .args([
            "--with-shell=/bin/sh -c", "--read0", "--ansi",
            "--delimiter=\t", "--with-nth=2..", "--accept-nth=1", "--id-nth=1",
            "--tabstop=1", "--no-input", "--raw", "--sync", "--gutter-raw= ", "--no-sort", "--layout=reverse",
            "--style=minimal", "--no-scrollbar", "--highlight-line", "--no-hscroll",
            "--no-separator", "--info=hidden", "--pointer=", "--marker=",
            "--header-border=bottom", "--footer-border=top", "--no-bold",
            "--color=fg:-1,bg:-1,fg+:#EEEEEE,bg+:#343434,header:-1:bold,footer:-1,gutter:-1,header-border:#363636,footer-border:#363636,hl:-1:regular,hl+:-1:regular,nomatch:-1:dim",
            "--bind=start:best,esc:abort,up:up-match,down:down-match,ctrl-k:up-match,ctrl-j:down-match",
            "--bind=scroll-up:up-match,scroll-down:down-match,home:best,end:last",
            r#"--bind=pgup:page-up+transform:if [ "$FZF_RAW" = 0 ]; then echo down-match; fi"#,
            r#"--bind=pgdn:page-down+transform:if [ "$FZF_RAW" = 0 ]; then echo down-match; fi"#,
            r#"--bind=left-click,shift-left-click,shift-right-click:transform:if [ "$FZF_RAW" = 0 ]; then echo down-match; fi"#,
            r#"--bind=right-click:transform:if [ "$FZF_RAW" = 1 ]; then echo 'trigger(space)'; else echo down-match; fi"#,
            r#"--bind=double-click:transform:if [ "$FZF_RAW" = 1 ]; then echo accept; else echo down-match; fi"#,
        ])
        .arg(bind(&tick, "tick"))
        .arg(format!(r#"--bind=load:unbind(load)+bg-transform:read -r done < "$ARCH_MENU/ready" && echo 'unbind[{tick}]+trigger(resize)'"#))
        .arg(bind("space", "toggle {1}"))
        .arg(bind("tab", "all {*1}"))
        .arg(bind("resize", "resize"))
        .arg(format!("--header={}", header(width)))
        .arg(format!("--footer={}", footer(width, &[], None, spinner.frame(0))))
        .stdin(Stdio::piped()).stdout(Stdio::piped())
        .spawn().map_err(|error| format!("Cannot open cleanup menu with fzf ({error}). See arch clean --help"))?;
    let (tx, rx) = std::sync::mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancelled = cancel.clone();
    std::thread::spawn(move || {
        let mut result = scan(&cache_options(), &|| cancelled.load(Ordering::Relaxed));
        if cancelled.load(Ordering::Relaxed) {
            return;
        }
        result.2.compact();
        if tx.send(result).is_ok() {
            let _ = writeln!(ready, "done");
        }
    });
    let (output, (marked, snapshot)) = std::thread::scope(|scope| -> Result<_> {
        let worker = scope.spawn(|| updates(dir.path(), events, replies, rx));
        let written = child
            .stdin
            .take()
            .unwrap()
            .write_all(rows(width, &[], None, spinner.frame(0)).as_bytes());
        let output = child.wait_with_output();
        cancel.store(true, Ordering::Relaxed);
        writeln!(stop, "stop")?;
        let snapshot = worker.join().unwrap()?;
        let output = output?;
        if output.status.success() {
            written?;
        }
        Ok((output, snapshot))
    })?;
    match output.status.code() {
        Some(1) if !marked.is_empty() => return Ok((marked, snapshot)),
        Some(1 | 130) => return Ok((Vec::new(), None)),
        Some(0) => (),
        _ => return fail(format!("Cleanup menu exited with {}", output.status)),
    }
    if !marked.is_empty() {
        return Ok((marked, snapshot));
    }
    let selected = String::from_utf8(output.stdout)?
        .lines()
        .map(|flag| {
            choices()
                .iter()
                .find(|(_, key)| *key == flag)
                .map(|_| flag.to_owned())
                .ok_or_else(|| "Unknown cleanup selection".into())
        })
        .collect::<Result<_>>()?;
    Ok((selected, snapshot))
}

pub(super) fn preview(report: &super::Report) {
    let width = content_width(dimensions().0);
    println!("{PAD}Cleanup preview");
    for row in &report.rows {
        let label = if row.id == Category::Shell {
            "Shell history · duplicates only"
        } else {
            row.label
        };
        let name = match row.entries {
            Some(n) if n > 0 => format!("{label} ({n})"),
            _ => label.to_owned(),
        };
        println!("{PAD}{}", columns(&name, &estimate(row), width));
        if let Some(error) = &row.error {
            println!(
                "{PAD}  {}",
                fit(
                    &error.replace(char::is_control, " "),
                    width.saturating_sub(2)
                )
            );
        }
    }
    let prefix = if report.unknown_bytes { "≥ " } else { "" };
    println!(
        "{PAD}{}",
        columns(
            "Estimated reclaimable",
            &format!("{prefix}{}", size(report.known_bytes)),
            width
        )
    );
}
