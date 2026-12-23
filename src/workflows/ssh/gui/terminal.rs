//! One VTE-owned PTY and shell or OpenSSH child per pane. GTK objects stay on the main context.
use super::{
    window::{Manager, Problem},
    *,
};
use crate::workflows::{
    runtime,
    ssh::{
        connection::Embedded,
        ui::SecretText,
        vault::{TerminalCursor, TerminalSettings},
    },
};
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};
use std::{
    cell::{Cell, RefCell},
    os::fd::OwnedFd,
    rc::Weak,
};
use vte4::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Connecting,
    Reconnecting,
    Lost,
    Connected,
    Disconnected,
    Failed,
}
impl State {
    pub fn live(self) -> bool {
        self.pending() || self == Self::Connected
    }
    fn pending(self) -> bool {
        matches!(self, Self::Connecting | Self::Reconnecting)
    }
    fn after_exit(self, status: Option<i32>, stopped: bool) -> Self {
        use std::os::unix::process::ExitStatusExt;
        if stopped {
            return Self::Disconnected;
        }
        let code = status.and_then(|raw| std::process::ExitStatus::from_raw(raw).code());
        // ssh exits 255 for transport failures. Other exit codes can be
        // returned by a remote command completing normally.
        match (self, code) {
            (Self::Connected, Some(255) | None) => Self::Lost,
            (Self::Connected, _) | (_, Some(0)) => Self::Disconnected,
            _ => Self::Failed,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Connecting => "Connecting",
            Self::Connected => "Connected",
            Self::Reconnecting => "Reconnecting",
            Self::Lost => "Connection lost",
            Self::Disconnected => "Disconnected",
            Self::Failed => "Failed",
        }
    }
}

#[derive(Default)]
struct Theme {
    family: String,
    size: Option<u16>,
    colors: std::collections::BTreeMap<String, String>,
}
impl Theme {
    fn load() -> Self {
        let mut theme = Self::default();
        if let Ok(config) = runtime::config() {
            let dir = config.join("ghostty");
            let mut files = std::collections::VecDeque::from(["config"]);
            let mut visited = std::collections::BTreeSet::new();
            while let Some(file) = files.pop_front() {
                if !visited.insert(file) {
                    continue;
                }
                if let Ok(data) = std::fs::read_to_string(dir.join(file)) {
                    for line in data.lines() {
                        let Some((key, value)) = line.split_once('=') else {
                            continue;
                        };
                        let value = value.trim().trim_matches('"');
                        match key.trim() {
                            "config-file" => match value.trim_start_matches('?') {
                                "appearance.conf" => files.push_back("appearance.conf"),
                                "wallust.conf" => files.push_back("wallust.conf"),
                                _ => {}
                            },
                            "font-family" if !value.is_empty() => theme.family = value.to_owned(),
                            "font-size" => theme.size = value.parse().ok(),
                            "palette" => {
                                if let Some((index, c)) = value.split_once('=') {
                                    theme.colors.insert(index.trim().into(), c.trim().into());
                                }
                            }
                            key if value.starts_with('#') => {
                                theme.colors.insert(key.into(), value.into());
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        theme
    }
    fn apply(&self, t: &vte4::Terminal, prefs: &TerminalSettings) {
        let color = |name: &str| {
            self.colors
                .get(name)
                .and_then(|s| gtk::gdk::RGBA::parse(s).ok())
        };
        let palette = (0..16)
            .map(|i| color(&i.to_string()))
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default();
        let fg = color("foreground").or_else(|| gtk::gdk::RGBA::parse("#d4d4d4").ok());
        let bg = color("background").or_else(|| gtk::gdk::RGBA::parse("#1e1e1e").ok());
        t.set_colors(
            fg.as_ref(),
            bg.as_ref(),
            &palette.iter().collect::<Vec<_>>(),
        );
        t.set_color_cursor(color("cursor-color").as_ref());
        t.set_color_highlight(color("selection-background").as_ref());
        t.set_color_highlight_foreground(color("selection-foreground").as_ref());
        let mut font = gtk::pango::FontDescription::new();
        font.set_family(if self.family.is_empty() {
            "monospace"
        } else {
            &self.family
        });
        font.set_size(
            i32::from(prefs.font_size.or(self.size).unwrap_or(12).clamp(6, 36)) * gtk::pango::SCALE,
        );
        t.set_font(Some(&font));
        t.set_cursor_shape(match prefs.cursor {
            TerminalCursor::Block => vte4::CursorShape::Block,
            TerminalCursor::Ibeam => vte4::CursorShape::Ibeam,
            TerminalCursor::Underline => vte4::CursorShape::Underline,
        });
        t.set_scrollback_lines(prefs.scrollback.clamp(100, 100000).into());
    }
}

#[derive(Clone)]
pub(super) enum Target {
    Ssh(String),
    Local,
}

fn local_shell() -> String {
    if let Ok(shell) = std::env::var("SHELL")
        && std::path::Path::new(&shell).is_absolute()
        && glib::find_program_in_path(&shell).is_some()
    {
        return shell;
    }
    // SAFETY: VTE returns a newly allocated string (or null) for the
    // current user's login shell. Transfer ownership to GLib.
    let login: Option<glib::GString> =
        unsafe { glib::translate::from_glib_full(vte4::ffi::vte_get_user_shell()) };
    login
        .filter(|s| !s.is_empty())
        .map_or_else(|| "/bin/sh".into(), |s| s.to_string())
}

pub struct Pane {
    pub id: u64,
    pub tab: u64,
    pub(super) target: Target,
    pub terminal: vte4::Terminal,
    pub frame: gtk::Box,
    pub close: gtk::Button,
    pub state: Cell<State>,
    pub port: Cell<Option<u16>>,
    owner: Weak<Manager>,
    theme: RefCell<Theme>,
    generation: Cell<u64>,
    child: RefCell<Option<OwnedFd>>,
    exit: Cell<Option<i32>>,
    stopping: Cell<bool>,
    launch: RefCell<Option<gio::Cancellable>>,
    plan: RefCell<Option<Embedded>>,
    monitor: RefCell<Option<gio::FileMonitor>>,
    askpass: RefCell<Option<glib::SourceId>>,
}
impl Pane {
    pub(super) fn new(m: &Rc<Manager>, id: u64, tab: u64, target: Target) -> Rc<Self> {
        let terminal = vte4::Terminal::new();
        terminal.set_hexpand(true);
        terminal.set_vexpand(true);
        terminal.set_allow_hyperlink(false);
        terminal.set_scroll_on_keystroke(true);
        terminal.search_set_wrap_around(true);
        let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
        frame.add_css_class("ssh-pane");
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .hexpand(true)
            .vexpand(true)
            .child(&terminal)
            .build();
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&scroll));
        let size = gtk::DrawingArea::builder().can_target(false).build();
        overlay.add_overlay(&size);
        let close = icon_button("x", "Close pane");
        close.set_child(Some(&outline("x", 12)));
        close.add_css_class("ssh-close-pane");
        close.set_halign(gtk::Align::End);
        close.set_valign(gtk::Align::Start);
        close.set_focus_on_click(false);
        close.set_visible(false);
        let weak = Rc::downgrade(m);
        close.connect_clicked(move |_| {
            if let Some(m) = weak.upgrade().filter(|m| m.unlocked.get()) {
                m.sessions.close_pane(&m, tab, id);
            }
        });
        overlay.add_overlay(&close);
        frame.append(&overlay);
        let p = Rc::new(Self {
            id,
            tab,
            target,
            terminal,
            frame,
            close,
            owner: Rc::downgrade(m),
            state: Cell::new(State::Disconnected),
            port: Default::default(),
            theme: Default::default(),
            generation: Default::default(),
            child: Default::default(),
            exit: Default::default(),
            stopping: Default::default(),
            launch: Default::default(),
            plan: Default::default(),
            monitor: Default::default(),
            askpass: Default::default(),
        });
        let weak = Rc::downgrade(&p);
        p.terminal.connect_child_exited(move |_, status| {
            if let Some(p) = weak.upgrade() {
                p.finish(Some(status));
            }
        });
        let weak = Rc::downgrade(m);
        size.connect_resize(move |_, _, _| {
            if let Some(m) = weak.upgrade() {
                m.sessions.dimensions();
            }
        });
        let weak = Rc::downgrade(&p);
        let focus = gtk::EventControllerFocus::new();
        focus.connect_enter(move |_| {
            if let Some(p) = weak.upgrade()
                && let Some(m) = p.owner.upgrade()
            {
                m.sessions.activate(p.tab, p.id);
            }
        });
        p.frame.add_controller(focus);
        let weak = Rc::downgrade(m);
        p.terminal.connect_copy_clipboard(move |t| {
            t.stop_signal_emission_by_name("copy-clipboard");
            if let Some(m) = weak.upgrade()
                && m.unlocked.get()
            {
                m.sessions.copy(t);
            }
        });
        let weak = Rc::downgrade(m);
        p.terminal.connect_paste_clipboard(move |t| {
            t.stop_signal_emission_by_name("paste-clipboard");
            if let Some(m) = weak.upgrade()
                && m.unlocked.get()
            {
                m.sessions.paste(&m);
            }
        });
        let weak = Rc::downgrade(m);
        p.terminal.connect_selection_changed(move |t| {
            if let Some(m) = weak.upgrade()
                && m.unlocked.get()
                && t.has_focus()
                && m.sessions.prefs.borrow().copy_selection
            {
                m.sessions.copy(t);
            }
        });
        p
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation.get()
    }

    pub fn configure(&self, prefs: &TerminalSettings) {
        self.theme.borrow().apply(&self.terminal, prefs);
        self.terminal.set_enable_a11y(true);
        self.terminal
            .set_input_enabled(self.state.get().live() && !self.stopping.get());
        self.terminal.set_audible_bell(true);
    }

    pub fn lock(&self) {
        self.terminal.set_input_enabled(false);
        self.terminal.set_enable_a11y(false);
        self.terminal.set_audible_bell(false);
        self.terminal.unselect_all();
        self.terminal.search_set_regex(None, 0);
        // OpenSSH may already have published its authenticated master
        // socket while the directory notification is still queued in GTK.
        self.authenticated();
        if self.state.get().pending() {
            self.stop();
        }
    }

    pub(super) fn is_local(&self) -> bool {
        matches!(self.target, Target::Local)
    }

    pub fn start(self: &Rc<Self>, m: &Rc<Manager>, pass: Option<SecretText>) {
        if !m.unlocked.get() || self.state.get().live() || self.stopping.get() {
            return;
        }
        self.generation.set(self.generation.get().wrapping_add(1));
        let retry = self.state.get() != State::Disconnected || self.exit.get().is_some();
        self.state.set(if retry {
            State::Reconnecting
        } else {
            State::Connecting
        });
        self.exit.set(None);
        self.port.set(None);
        self.terminal.set_input_enabled(true);
        m.sessions.update();
        let Target::Ssh(host) = &self.target else {
            self.theme.replace(Theme::load());
            self.configure(&m.sessions.prefs.borrow());
            if retry {
                self.terminal.reset(true, false);
            }
            let shell = local_shell();
            self.spawn_child(
                glib::home_dir().to_str(),
                &[&shell],
                &["COLORTERM=truecolor"],
            );
            return;
        };
        let worker = m.worker.clone();
        let host = host.clone();
        let weak = Rc::downgrade(self);
        let generation = self.generation.get();
        let view = m.view_generation.get();
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(move || {
                let connection = worker
                    .lock()
                    .expect("SSH worker")
                    .as_mut()
                    .ok_or(Problem::Locked)?
                    .prepare_connect(&host, pass)?;
                Ok::<_, Problem>((connection.prepare_embedded()?, Theme::load()))
            })
            .await;
            let Some(p) = weak.upgrade() else { return };
            let Some(m) = p.owner.upgrade() else { return };
            if generation != p.generation.get()
                || view != m.view_generation.get()
                || !m.unlocked.get()
                || m.closed.get()
            {
                return;
            }
            match result {
                Ok(Ok((plan, theme))) => {
                    p.theme.replace(theme);
                    p.configure(&m.sessions.prefs.borrow());
                    if retry {
                        // Reset terminal modes for the new shell, retaining history.
                        p.terminal.reset(true, false);
                    }
                    p.spawn(plan);
                }
                other => {
                    p.finish_inner(None, false);
                    match other {
                        Ok(Err(Problem::Locked)) => m.lock(),
                        Ok(Err(Problem::Passphrase)) => m.secrets(
                            "Unlock SSH key",
                            &["Key passphrase"],
                            "Connect",
                            move |m, mut values| {
                                if let Some(p) = weak.upgrade() {
                                    p.start(m, values.pop());
                                }
                            },
                        ),
                        _ => m.feedback.connection_failed(),
                    }
                }
            }
        });
    }

    fn spawn(self: &Rc<Self>, plan: Embedded) {
        let Ok(monitor) = gio::File::for_path(plan.directory())
            .monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)
        else {
            self.finish(None);
            return;
        };
        let weak = Rc::downgrade(self);
        monitor.connect_changed(move |_, _, _, _| {
            if let Some(p) = weak.upgrade() {
                p.authenticated();
            }
        });
        self.monitor.replace(Some(monitor));
        self.port.set(plan.port);
        self.spawn_child(
            None,
            &plan.argv.iter().map(String::as_str).collect::<Vec<_>>(),
            &plan
                .environment
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
        );
        self.plan.replace(Some(plan));
    }

    fn spawn_child(self: &Rc<Self>, cwd: Option<&str>, argv: &[&str], environment: &[&str]) {
        let cancel = gio::Cancellable::new();
        self.launch.replace(Some(cancel.clone()));
        let p = self.clone();
        self.terminal.spawn_async(
            vte4::PtyFlags::DEFAULT,
            cwd,
            argv,
            environment,
            glib::SpawnFlags::empty(),
            || {},
            -1,
            Some(&cancel),
            move |result| {
                p.launch.take();
                let Ok(pid) = result else {
                    p.finish(None);
                    return;
                };
                let Some(pid) = Pid::from_raw(pid.0) else {
                    p.finish(None);
                    return;
                };
                let Ok(fd) = pidfd_open(pid, PidfdFlags::empty()) else {
                    let _ = rustix::process::kill_process(pid, Signal::TERM);
                    return;
                };
                p.child.replace(Some(fd));
                if p.stopping.get() {
                    p.signal();
                    return;
                }
                if p.is_local() {
                    p.state.set(State::Connected);
                    if let Some(m) = p.owner.upgrade() {
                        m.sessions.update();
                    }
                    return;
                }
                let ask_fd = p.plan.borrow().as_ref().and_then(Embedded::password_fd);
                if let Some(fd) = ask_fd {
                    let weak = Rc::downgrade(&p);
                    let source =
                        glib::source::unix_fd_add_local(fd, glib::IOCondition::IN, move |_, _| {
                            if let Some(p) = weak.upgrade() {
                                let sent = p.plan.borrow_mut().as_mut().map(|plan| {
                                    plan.offer_password(pid.as_raw_nonzero().get() as u32)
                                });
                                if matches!(sent, Some(Ok(false))) {
                                    return glib::ControlFlow::Continue;
                                }
                                p.askpass.take();
                            }
                            glib::ControlFlow::Break
                        });
                    p.askpass.replace(Some(source));
                }
                p.authenticated();
            },
        );
    }
    fn authenticated(&self) {
        if self.stopping.get()
            || !self.state.get().pending()
            || !self
                .plan
                .borrow()
                .as_ref()
                .is_some_and(Embedded::is_authenticated)
        {
            return;
        }
        self.state.set(State::Connected);
        self.clear_sources();
        if let Some(plan) = self.plan.borrow_mut().as_mut() {
            plan.authenticated();
        }
        if let Some(m) = self.owner.upgrade() {
            m.sessions.update();
        }
    }
    fn clear_sources(&self) {
        if let Some(s) = self.askpass.take() {
            s.remove();
        }
        if let Some(m) = self.monitor.take() {
            m.cancel();
        }
    }
    fn finish(&self, exit: Option<i32>) {
        self.finish_inner(exit, true)
    }
    fn finish_inner(&self, exit: Option<i32>, report: bool) {
        let report = report && self.state.get().live();
        self.clear_sources();
        self.plan.take();
        self.child.take();
        self.exit.set(exit);
        let stopped = self.stopping.replace(false);
        self.state
            .set(if self.is_local() && (exit.is_some() || stopped) {
                State::Disconnected
            } else {
                self.state.get().after_exit(exit, stopped)
            });
        self.terminal.set_input_enabled(false);
        if let Some(m) = self.owner.upgrade() {
            if report && !m.closed.get() {
                match self.state.get() {
                    State::Failed if self.is_local() => {
                        m.message("Could not launch the local shell.")
                    }
                    State::Failed => m.feedback.connection_failed(),
                    State::Lost => m.feedback.send(
                        "Connection lost",
                        "The SSH connection dropped.",
                        "warning",
                        None,
                    ),
                    _ => {}
                }
            }
            m.sessions.exited(self.id);
        }
    }
    fn signal(&self) {
        if let Some(fd) = self.child.borrow().as_ref() {
            // Interactive shells may ignore SIGTERM. Closing the terminal
            // should deliver the same hangup as closing a controlling PTY.
            let signal = if self.is_local() {
                Signal::HUP
            } else {
                Signal::TERM
            };
            let _ = pidfd_send_signal(fd, signal);
            if let Ok(fd) = fd.try_clone() {
                glib::timeout_add_seconds_local_once(2, move || {
                    let _ = pidfd_send_signal(fd, Signal::KILL);
                });
            }
        }
    }
    pub fn stop(&self) {
        if !self.state.get().live() || self.stopping.replace(true) {
            return;
        }
        self.generation.set(self.generation.get().wrapping_add(1));
        self.terminal.set_input_enabled(false);
        self.clear_sources();
        self.plan.take();
        if let Some(cancel) = self.launch.borrow().as_ref() {
            cancel.cancel();
        } else if self.child.borrow().is_some() {
            self.signal();
        } else {
            self.finish(None);
        }
    }
}

#[cfg(test)]
impl Pane {
    pub(super) fn local_child(self: &Rc<Self>) {
        self.test_child(State::Connected, &["/usr/bin/sleep", "30"]);
    }

    pub(super) fn test_child(self: &Rc<Self>, state: State, argv: &[&str]) {
        let host = crate::workflows::ssh::Host {
            alias: "fixture".into(),
            hostname: "127.0.0.1".into(),
            port: Some(2222),
            ..Default::default()
        };
        let mut plan = Embedded::new(&host, true, None, None).unwrap();
        plan.argv = argv.iter().map(|s| s.to_string()).collect();
        self.state.set(state);
        self.configure(&TerminalSettings::default());
        self.spawn(plan);
    }
}

#[cfg(test)]
#[test]
fn ssh_exit_status_distinguishes_transport_loss_from_shell_exit() {
    for (state, exit, stopped, expected) in [
        (State::Connected, 255 << 8, false, State::Lost),
        (State::Connected, 15, false, State::Lost),
        (State::Connected, 15, true, State::Disconnected),
        (State::Connected, 1 << 8, false, State::Disconnected),
        (State::Connected, 0, false, State::Disconnected),
        (State::Connecting, 255 << 8, false, State::Failed),
        (State::Reconnecting, 255 << 8, false, State::Failed),
    ] {
        assert_eq!(
            state.after_exit(Some(exit), stopped).label(),
            expected.label()
        );
    }
}

#[cfg(test)]
impl Pane {
    // Publish the same marker OpenSSH creates, without dispatching the
    // directory monitor until the caller has locked the vault.
    pub(super) fn publish_control(&self) -> std::os::unix::net::UnixListener {
        let plan = self.plan.borrow();
        std::os::unix::net::UnixListener::bind(plan.as_ref().unwrap().directory().join("control"))
            .unwrap()
    }
}
