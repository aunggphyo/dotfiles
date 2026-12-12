//! Terminal system monitor. Slow hardware and desktop actions each have their
//! own worker so a stalled sysfs or compositor request cannot block input.
mod config;
mod hardware;
mod hypr;
mod input;
mod intel;
pub(crate) mod launcher;
mod metrics;
mod process;
mod state;
mod ui;

use crate::common::{Result, fail};
use crossterm::{
    cursor::Show,
    event::{DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture},
    execute,
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{Terminal, backend::CrosstermBackend};
use std::{
    cell::Cell,
    io::{self, IsTerminal, Write},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

static STOP: AtomicBool = AtomicBool::new(false);
extern "C" fn stop(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

struct TerminalGuard;
impl TerminalGuard {
    fn enter() -> io::Result<Self> {
        let guard = Self;
        terminal::enable_raw_mode()?;
        execute!(
            io::stdout(),
            EnterAlternateScreen,
            EnableMouseCapture,
            EnableBracketedPaste
        )?;
        Ok(guard)
    }
}
impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = execute!(
            io::stdout(),
            DisableBracketedPaste,
            DisableMouseCapture,
            LeaveAlternateScreen,
            Show
        );
        let _ = terminal::disable_raw_mode();
    }
}

fn running() -> bool {
    !STOP.load(Ordering::Relaxed)
}

// TerminalGuard restores the cursor and screen. Silence Ratatui's duplicate
// cursor write at drop, since its error reporting can panic if stderr is the
// same disconnected PTY.
struct TerminalOutput<'a>(&'a Cell<bool>, io::Stdout);
impl Write for TerminalOutput<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0.get() {
            Ok(bytes.len())
        } else {
            self.1.write(bytes)
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        if self.0.get() { Ok(()) } else { self.1.flush() }
    }
}
struct SilenceOnDrop<'a>(&'a Cell<bool>);
impl Drop for SilenceOnDrop<'_> {
    fn drop(&mut self) {
        self.0.set(true);
    }
}

type Slot<T> = Arc<Mutex<Option<T>>>;
type HardwareSample = (
    metrics::Storage,
    Vec<hardware::Gpu>,
    Option<hardware::Power>,
    Option<f64>,
);
fn worker<T: Send + 'static>(
    name: &str,
    interval: Arc<AtomicU64>,
    sections: Arc<AtomicU64>,
    minimum: u64,
    mut sample: impl FnMut() -> T + Send + 'static,
) -> io::Result<(Slot<T>, thread::Thread)> {
    let slot: Slot<T> = Arc::default();
    let output = Arc::clone(&slot);
    let worker = thread::Builder::new().name(name.into()).spawn(move || {
        while !STOP.load(Ordering::Relaxed) {
            let start = std::time::Instant::now();
            let mask = sections.load(Ordering::Relaxed);
            let sample = sample();
            *output.lock().unwrap() = Some(sample);
            loop {
                let period = Duration::from_millis(interval.load(Ordering::Relaxed).max(minimum));
                let left = period.saturating_sub(start.elapsed());
                if left.is_zero() || !running() || sections.load(Ordering::Relaxed) != mask {
                    break;
                }
                thread::park_timeout(left);
            }
        }
    })?;
    Ok((slot, worker.thread().clone()))
}
fn signals() -> io::Result<()> {
    // SAFETY: process-lifetime handler uses only a lock-free atomic store.
    unsafe {
        for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT] {
            if libc::signal(sig, stop as *const () as libc::sighandler_t) == libc::SIG_ERR {
                return Err(io::Error::last_os_error());
            }
        }
    }
    Ok(())
}
fn terminal_hung_up() -> bool {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    let stdin = io::stdin();
    let mut fd = [PollFd::new(&stdin, PollFlags::IN)];
    poll(&mut fd, Some(&Timespec::default())).is_ok()
        && fd[0]
            .revents()
            .intersects(PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL)
}
pub fn main(args: &[String]) -> Result<()> {
    if args
        .iter()
        .any(|arg| matches!(arg.as_str(), "--help" | "-h"))
    {
        println!("{}", config::HELP);
        return Ok(());
    }
    if args == ["--launch"] {
        return crate::workflows::launch_current_terminal(&std::env::current_exe()?, &["top"]);
    }
    let mut config = config::Config::load()?;
    config.parse(args)?;
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return fail("arch top requires an interactive terminal");
    }
    signals()?;
    let mut app = state::App::new(config);
    let mut theme = ui::Theme::load(&app.config.theme);
    let refresh = Arc::new(AtomicU64::new(app.config.refresh));
    let sections = Arc::new(AtomicU64::new(app.config.collection_mask()));
    let fast_sections = Arc::clone(&sections);
    let mut collector = None;
    let (fast, fast_thread) = worker(
        "arch-top-proc",
        Arc::clone(&refresh),
        Arc::clone(&sections),
        0,
        move || {
            collector
                .get_or_insert_with(metrics::Collector::new)
                .collect(fast_sections.load(Ordering::Relaxed))
        },
    )?;
    let mut hardware = None;
    let slow_sections = Arc::clone(&sections);
    let (slow, slow_thread): (Slot<HardwareSample>, _) = worker(
        "arch-top-hardware",
        Arc::clone(&refresh),
        Arc::clone(&sections),
        2000,
        move || {
            let collector = hardware.get_or_insert_with(metrics::SlowCollector::new);
            let (storage, gpus, power) = collector.collect(slow_sections.load(Ordering::Relaxed));
            (storage, gpus, power, collector.cpu_temperature)
        },
    )?;
    let windows: Slot<Vec<hypr::Window>> = Arc::default();
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|s| !s.is_empty()) {
        let output = Arc::clone(&windows);
        thread::Builder::new()
            .name("arch-top-hypr".into())
            .spawn(move || hypr::listen(|windows| *output.lock().unwrap() = Some(windows)))?;
    }
    let (request, actions) = mpsc::sync_channel(1);
    let (response, results) = mpsc::channel();
    thread::Builder::new()
        .name("arch-top-actions".into())
        .spawn(move || {
            while let Ok(action) = actions.recv() {
                let result = match action {
                    input::Action::Focus(window) => hypr::focus(&window),
                    input::Action::Terminate(targets) => process::terminate(&targets),
                    _ => continue,
                };
                if response
                    .send(result.map_err(|err| err.to_string()))
                    .is_err()
                {
                    break;
                }
            }
        })?;
    let _guard = TerminalGuard::enter()?;
    let silence = Cell::new(false);
    let mut terminal = Terminal::new(CrosstermBackend::new(TerminalOutput(
        &silence,
        io::stdout(),
    )))?;
    let _silence_on_drop = SilenceOnDrop(&silence);
    let events = input::events()?;
    let mut hit = ui::Hit::default();
    let mut redraw = true;
    while running() && !terminal_hung_up() {
        let updated_windows = windows.lock().unwrap().take();
        if let Some(windows) = updated_windows {
            app.windows = windows;
            app.rebuild();
            redraw = true;
        }
        let snapshot = fast.lock().unwrap().take();
        if let Some(snapshot) = snapshot {
            app.update(snapshot);
            redraw = true;
        }
        if let Some((storage, gpus, power, temperature)) = slow.lock().unwrap().take() {
            (app.storage, app.gpus, app.power, app.temperature) =
                (storage, gpus, power, temperature);
            redraw = true;
        }
        if let Ok(Err(error)) = results.try_recv() {
            app.modal = Some(state::Modal::Message(error));
            redraw = true;
        }
        if redraw {
            if let Err(error) = terminal.draw(|frame| {
                hit = ui::render(frame, &mut app, &theme);
            }) {
                if terminal_hung_up() {
                    break;
                }
                return Err(error.into());
            }
            redraw = false;
        }
        let event = match events.recv_timeout(Duration::from_millis(50)) {
            Ok(Ok(event)) => event,
            Ok(Err(_)) if terminal_hung_up() => break,
            Ok(Err(error)) => return Err(error.into()),
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        let theme_before = app.config.theme.clone();
        match input::handle(&mut app, &hit, event) {
            Some(input::Action::Quit) => break,
            Some(input::Action::Save) => match app.config.save() {
                Ok(()) => app.modal = Some(state::Modal::Message("Preferences saved".into())),
                Err(error) => app.modal = Some(state::Modal::Message(error.to_string())),
            },
            Some(action) => {
                if request.try_send(action).is_err() {
                    app.modal = Some(state::Modal::Message(
                        "Another process action is pending".into(),
                    ));
                }
            }
            None => {}
        }
        if app.config.theme != theme_before {
            theme = ui::Theme::load(&app.config.theme);
        }
        let old_refresh = refresh.swap(app.config.refresh, Ordering::Relaxed);
        let mask = app.config.collection_mask();
        let old_mask = sections.swap(mask, Ordering::Relaxed);
        if old_refresh != app.config.refresh || old_mask != mask {
            fast_thread.unpark();
            slow_thread.unpark();
        }
        redraw = true;
    }
    STOP.store(true, Ordering::Relaxed);
    Ok(())
}
