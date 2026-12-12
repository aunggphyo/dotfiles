use super::{
    hypr::Window,
    process::Identity,
    state::{App, Modal},
    ui::{Hit, SETTINGS},
};
use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use ratatui::layout::Position;

/// Keep terminal decoding off the UI thread. In particular, a PTY hangup can
/// leave Crossterm's reader spinning in a read loop instead of returning EOF.
pub fn events() -> std::io::Result<std::sync::mpsc::Receiver<std::io::Result<Event>>> {
    let (send, receive) = std::sync::mpsc::sync_channel(32);
    std::thread::Builder::new()
        .name("arch-top-input".into())
        .spawn(move || {
            while super::running() {
                let event = crossterm::event::read();
                let failed = event.is_err();
                if send.send(event).is_err() || failed {
                    break;
                }
            }
        })?;
    Ok(receive)
}

pub enum Action {
    Quit,
    Focus(Window),
    Terminate(Vec<Identity>),
    Save,
}
fn change_setting(app: &mut App, index: usize, backward: bool) {
    fn step<T: Copy + PartialEq>(options: &[T], value: T, backward: bool) -> T {
        let index = options
            .iter()
            .position(|option| *option == value)
            .unwrap_or(0);
        options[(index + if backward { options.len() - 1 } else { 1 }) % options.len()]
    }
    let config = &mut app.config;
    match index {
        0 => {
            config.refresh = step(
                &[250, 500, 1000, 1500, 2000, 5000, 10000, 30000, 60000],
                config.refresh,
                backward,
            )
        }
        1 => config.compact = !config.compact,
        2 => config.grouped = !config.grouped,
        3 => {
            config.sort = step(
                &["name", "pid", "cpu", "memory", "threads"],
                config.sort.as_str(),
                backward,
            )
            .into()
        }
        4 => config.descending = !config.descending,
        5 => app.cycle_network(),
        6 => {
            config.theme = if config.theme == "arch" {
                "terminal"
            } else {
                "arch"
            }
            .into()
        }
        7..=13 => {
            let section = [
                "cpu",
                "memory",
                "gpu",
                "disk",
                "network",
                "processes",
                "power",
            ][index - 7];
            if config.has(section) {
                config.sections.retain(|s| s != section);
            } else {
                config.sections.push(section.into());
            }
        }
        _ => {}
    }
    app.rebuild();
}
pub fn handle(app: &mut App, hit: &Hit, event: Event) -> Option<Action> {
    match event {
        Event::Key(key) if key.kind != KeyEventKind::Release => {
            if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                return Some(Action::Quit);
            }
            if let Some(modal) = app.modal.take() {
                match modal {
                    Modal::Setup(mut index) => {
                        match key.code {
                            KeyCode::Esc | KeyCode::F(2) => return None,
                            KeyCode::Up => index = index.saturating_sub(1),
                            KeyCode::Down => index = (index + 1).min(SETTINGS.len() - 1),
                            KeyCode::Enter
                            | KeyCode::Char(' ')
                            | KeyCode::Right
                            | KeyCode::Left => {
                                change_setting(app, index, key.code == KeyCode::Left)
                            }
                            KeyCode::Char('s') => {
                                app.modal = Some(Modal::Setup(index));
                                return Some(Action::Save);
                            }
                            _ => {}
                        }
                        app.modal = Some(Modal::Setup(index));
                    }
                    Modal::Kill { name, targets } => match key.code {
                        KeyCode::Char('y') if key.kind == KeyEventKind::Press => {
                            return Some(Action::Terminate(targets));
                        }
                        KeyCode::Esc => {}
                        _ => app.modal = Some(Modal::Kill { name, targets }),
                    },
                    modal if key.code != KeyCode::Esc => app.modal = Some(modal),
                    _ => {}
                }
                return None;
            }
            if app.filtering {
                match key.code {
                    KeyCode::Esc | KeyCode::Enter => app.filtering = false,
                    KeyCode::Backspace => {
                        app.filter.pop();
                        app.rebuild();
                    }
                    KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        app.filter.clear();
                        app.rebuild();
                    }
                    KeyCode::Char(c)
                        if !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                            && app.filter.len() < 256 =>
                    {
                        app.filter.push(c);
                        app.rebuild();
                    }
                    KeyCode::Up => app.navigate(-1),
                    KeyCode::Down => app.navigate(1),
                    _ => {}
                }
                return None;
            }
            match key.code {
                KeyCode::Char('q') => return Some(Action::Quit),
                KeyCode::Char('/') if app.config.has("processes") => app.filtering = true,
                KeyCode::Esc if !app.filter.is_empty() => {
                    app.filter.clear();
                    app.rebuild();
                }
                KeyCode::Up => app.navigate(-1),
                KeyCode::Down => app.navigate(1),
                KeyCode::PageUp => app.navigate(-(hit.rows.height.max(1) as isize)),
                KeyCode::PageDown => app.navigate(hit.rows.height.max(1) as isize),
                KeyCode::Home => {
                    app.cursor = 0;
                    app.focus_index = 0;
                }
                KeyCode::End => {
                    app.cursor = app.rows.len().saturating_sub(1);
                    app.focus_index = 0;
                }
                KeyCode::Enter => app.toggle(),
                KeyCode::Char('n') => app.sort("name"),
                KeyCode::Char('p') => app.sort("pid"),
                KeyCode::Char('c') => app.sort("cpu"),
                KeyCode::Char('m') => app.sort("memory"),
                KeyCode::Char('t') => app.sort("threads"),
                KeyCode::Char('r') => {
                    app.config.descending = !app.config.descending;
                    app.rebuild();
                }
                KeyCode::Char('g') => {
                    app.config.grouped = !app.config.grouped;
                    app.rebuild();
                }
                KeyCode::Tab => app.cycle_network(),
                KeyCode::Char(']') => app.gpu_index = (app.gpu_index + 1) % app.gpus.len().max(1),
                KeyCode::Char('[') => app.disk_offset = app.disk_offset.saturating_sub(1),
                KeyCode::Char('}') => {
                    app.disk_offset = (app.disk_offset + 1).min(
                        app.storage
                            .disks
                            .len()
                            .saturating_sub(hit.disks.height.saturating_sub(3) as usize),
                    )
                }
                KeyCode::Left => app.core_offset = app.core_offset.saturating_sub(2),
                KeyCode::Right => {
                    app.core_offset =
                        (app.core_offset + 2).min(app.snapshot.cpu.cores.len().saturating_sub(1))
                }
                KeyCode::Char('i') => {
                    if let Some(row) = app.selected() {
                        app.modal = Some(Modal::Details(row.id));
                    }
                }
                KeyCode::Char('f') if key.kind == KeyEventKind::Press => {
                    if let Some(row) = app.selected().filter(|r| !r.windows.is_empty()) {
                        let window = row.windows[app.focus_index % row.windows.len()].clone();
                        app.focus_index = app.focus_index.wrapping_add(1);
                        return Some(Action::Focus(window));
                    }
                }
                KeyCode::F(2) => app.modal = Some(Modal::Setup(0)),
                KeyCode::F(9) if key.kind == KeyEventKind::Press => {
                    if let Some(row) = app.selected() {
                        let (name, targets) = if row.group {
                            (row.name.clone(), row.members.clone())
                        } else {
                            (format!("{} ({})", row.name, row.id.pid), vec![row.id])
                        };
                        app.modal = Some(Modal::Kill { name, targets });
                    }
                }
                _ => {}
            }
        }
        Event::Paste(text) if app.filtering && app.modal.is_none() => {
            let capacity = 256usize.saturating_sub(app.filter.chars().count());
            app.filter
                .extend(text.chars().filter(|c| !c.is_control()).take(capacity));
            app.rebuild();
        }
        Event::Mouse(mouse) if app.modal.is_none() => {
            let pos = Position::new(mouse.column, mouse.row);
            let delta = match mouse.kind {
                MouseEventKind::ScrollUp => -3,
                MouseEventKind::ScrollDown => 3,
                _ => 0,
            };
            if delta != 0 {
                if hit.disks.contains(pos) {
                    app.disk_offset = app.disk_offset.saturating_add_signed(delta).min(
                        app.storage
                            .disks
                            .len()
                            .saturating_sub(hit.disks.height.saturating_sub(3) as usize),
                    );
                } else if hit.rows.contains(pos) {
                    app.navigate(delta);
                }
            } else if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                if hit.filter.contains(pos) {
                    app.filtering = true;
                } else if let Some((_, key)) =
                    hit.columns.iter().find(|(rect, _)| rect.contains(pos))
                {
                    app.filtering = false;
                    app.sort(key);
                } else if hit.rows.contains(pos) {
                    let index = app.offset + usize::from(pos.y - hit.rows.y);
                    if index < app.rows.len() {
                        app.filtering = false;
                        app.cursor = index;
                        app.focus_index = 0;
                        if pos.x <= hit.rows.x + 1 {
                            app.toggle();
                        }
                    }
                }
            }
        }
        _ => {}
    }
    None
}
