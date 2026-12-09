use super::{
    backend::{self, Connection},
    ip,
};
use crate::vpn::{
    network::{Event, NetworkStateManager, Phase, Provider},
    outline::backend as outline,
};
use gtk4::{gio, glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    ffi::OsStr,
    fs,
    rc::Rc,
    time::{Duration, Instant},
};

pub struct Model {
    pub connection: Connection,
    pub region: String,
    pub protocol: String,
    pub observed: Option<Instant>,
    pub error: String,
}
pub struct VpnManager {
    pub model: RefCell<Model>,
    pub busy: Cell<bool>,
    pub switching: Cell<bool>,
    polling: Cell<bool>,
    pub opening: Cell<bool>,
    pub pending_toggle: Cell<bool>,
    generation: Cell<u64>,
    cancel_completed: Cell<bool>,
    pub network: RefCell<NetworkStateManager>,
    pub outline: RefCell<(outline::State, Option<std::time::SystemTime>)>,
    scheduled: Cell<Option<u64>>,
    pub network_monitor: RefCell<Option<crate::vpn::network_monitor::NetworkMonitor>>,
    cancel_marker: RefCell<Option<Option<String>>>,
    operation: RefCell<Option<Operation>>,
    pub ui: RefCell<Option<super::ui::Ui>>,
    monitors: RefCell<Vec<gio::Subprocess>>,
    pub app: gtk4::Application,
}

struct Operation {
    task: glib::JoinHandle<()>,
    lock: Rc<fs::File>,
    disconnect: bool,
}
impl Operation {
    fn cancel(self) -> Rc<fs::File> {
        self.task.abort();
        self.lock
    }
}

fn waybar_text(country: Option<&str>) -> String {
    country
        .map(str::trim)
        .filter(|code| code.len() == 2 && code.bytes().all(|b| b.is_ascii_alphabetic()))
        .map(|code| format!("{} {}", ip::flag(code), ip::country_name(code)))
        .unwrap_or_else(|| "󰒃 Offline".into())
}

impl VpnManager {
    pub fn new(app: &gtk4::Application) -> Rc<Self> {
        Rc::new(Self {
            model: RefCell::new(Model {
                connection: Connection::Unknown,
                region: String::new(),
                protocol: String::new(),
                observed: None,
                error: String::new(),
            }),
            busy: Cell::new(false),
            switching: Cell::new(false),
            polling: Cell::new(false),
            opening: Cell::new(false),
            pending_toggle: Cell::new(false),
            generation: Cell::new(0),
            cancel_completed: Cell::new(false),
            network: Default::default(),
            outline: RefCell::new((outline::State::Disconnected, None)),
            scheduled: Default::default(),
            network_monitor: Default::default(),
            cancel_marker: Default::default(),
            operation: RefCell::new(None),
            ui: RefCell::new(None),
            monitors: RefCell::new(vec![]),
            app: app.clone(),
        })
    }
    pub fn publish(&self) {
        let m = self.model.borrow();
        let label = if m.region.is_empty() {
            "Unavailable".into()
        } else {
            backend::location(&m.region)
        };
        let network = self.network.borrow();
        let address = network
            .current()
            .map(|ip| ip.ip.to_string())
            .unwrap_or_else(|| network.message().into());
        let text = waybar_text(network.current().and_then(|ip| ip.country.as_deref()));
        let tooltip = format!(
            "ExpressVPN: {}\nLocation: {label}\nPublic IP: {address}{}",
            m.connection.label(),
            if m.error.is_empty() {
                String::new()
            } else {
                format!("\n{}", m.error)
            }
        );
        let json = serde_json::json!({"text":text,"tooltip":tooltip,"class":m.connection.class(), "busy": self.busy.get()});
        drop(m);
        if let Ok(path) = super::status_path() {
            // Atomic replacement; the Waybar reader watches the parent directory.
            if let Ok(mut file) = tempfile::NamedTempFile::new_in(path.parent().unwrap()) {
                use std::io::Write;
                if writeln!(file, "{json}").is_ok() {
                    let _ = file.persist(path);
                }
            }
        }
        if let Some(ui) = self.ui.borrow().as_ref() {
            ui.render(self);
        }
    }
    pub fn network_event(self: &Rc<Self>, event: Event) {
        let before = self.network.borrow().generation();
        self.network.borrow_mut().observe(event);
        if self.network.borrow().generation() != before {
            self.publish();
        }
        self.schedule_lookup();
    }

    pub(crate) fn schedule_lookup(self: &Rc<Self>) {
        if self.switching.get() {
            return;
        }
        let Some(ticket) = self.network.borrow().ticket() else {
            return;
        };
        if self.scheduled.replace(Some(ticket)) == Some(ticket) {
            return;
        }
        let this = self.clone();
        glib::spawn_future_local(async move {
            glib::timeout_future(Duration::from_millis(900)).await;
            if this.scheduled.get() != Some(ticket) {
                return;
            }
            this.scheduled.set(None);
            if this.switching.get() {
                return;
            }
            let outline = this.network.borrow_mut().begin(ticket);
            if let Some(outline) = outline {
                let result = ip::IpDetectionService::fetch(outline).await;
                this.network.borrow_mut().finish(ticket, result);
                this.publish();
                this.schedule_lookup();
            }
        });
    }

    pub fn observe_outline(self: &Rc<Self>) {
        let state = outline::status().unwrap_or_else(|e| outline::State::Error(e.to_string()));
        let session = if state == outline::State::Connected {
            outline::ready_since()
        } else {
            None
        };
        let phase = match &state {
            outline::State::Connecting => Phase::Connecting,
            outline::State::Disconnecting => Phase::Disconnecting,
            outline::State::Connected => Phase::Up(format!("{session:?}")),
            outline::State::Disconnected => Phase::Down,
            outline::State::Error(_) => Phase::Unknown,
        };
        self.network_event(Event::Vpn(Provider::Outline, phase));
        if state == outline::State::Disconnected || state == outline::State::Connected {
            let marker = outline::runtime()
                .ok()
                .and_then(|dir| fs::read_to_string(dir.join("last-cancel")).ok());
            if self
                .cancel_marker
                .replace(Some(marker.clone()))
                .is_some_and(|previous| previous != marker)
            {
                self.network_event(Event::Cancelled);
            }
        }
        if *self.outline.borrow() != (state.clone(), session) {
            self.outline.replace((state, session));
            self.publish();
        }
    }

    pub fn refresh(self: &Rc<Self>) {
        self.generation.set(self.generation.get() + 1);
        let generation = self.generation.get();
        let this = self.clone();
        glib::spawn_future_local(async move {
            glib::timeout_future(Duration::from_millis(250)).await;
            if this.generation.get() == generation {
                this.poll_status();
            }
        });
    }

    pub fn poll_status(self: &Rc<Self>) {
        if self.busy.get() || self.polling.replace(true) {
            return;
        }
        let generation = self.generation.get();
        let this = self.clone();
        glib::spawn_future_local(async move {
            let result = async {
                let state = backend::cli(&["get", "connectionstate"]).await?;
                let mut region = backend::cli(&["get", "region"]).await?;
                let summary = backend::cli(&["status"]).await.unwrap_or_default();
                let protocol = summary
                    .lines()
                    .find_map(|line| line.strip_prefix("Protocol in use: ").map(str::to_owned))
                    .unwrap_or_default();
                if Connection::parse(&state) == Connection::Connected {
                    if let Some(actual) = summary
                        .lines()
                        .find_map(|line| line.strip_prefix("Connected to "))
                    {
                        region = actual.trim().to_owned();
                    }
                    if region == "smart" || region.starts_with("Smart (") {
                        region = backend::cli(&["get", "smart"]).await?;
                    }
                }
                Ok::<_, String>((Connection::parse(&state), region, protocol))
            }
            .await;
            this.polling.set(false);
            if this.generation.get() != generation {
                this.poll_status();
                return;
            }
            let phase = match result {
                Ok((connection, region, protocol)) => {
                    let mut m = this.model.borrow_mut();
                    if m.connection == Connection::Unknown {
                        m.error.clear();
                    }
                    if connection == Connection::Connected {
                        if m.observed.is_none() || m.region != region {
                            m.observed = Some(Instant::now());
                        }
                    } else {
                        m.observed = None;
                    }
                    m.connection = connection;
                    m.region = region;
                    m.protocol = protocol;
                    match connection {
                        Connection::Connected => Phase::Up(m.region.clone()),
                        Connection::Disconnected => Phase::Down,
                        Connection::Connecting | Connection::Reconnecting => Phase::Connecting,
                        Connection::Disconnecting => Phase::Disconnecting,
                        _ => Phase::Unknown,
                    }
                }
                Err(error) => {
                    let mut m = this.model.borrow_mut();
                    m.connection = Connection::Unknown;
                    m.region.clear();
                    m.protocol.clear();
                    m.observed = None;
                    m.error = error;
                    Phase::Unknown
                }
            };
            let cancelled = phase == Phase::Down && this.cancel_completed.replace(false);
            this.network_event(Event::Vpn(Provider::Express, phase));
            if cancelled {
                this.network_event(Event::Cancelled);
            }
            this.publish();
            if this.pending_toggle.replace(false) {
                if this.model.borrow().connection.stable() {
                    this.operate(None);
                } else {
                    this.error("Cannot toggle VPN: connection state is unavailable.");
                }
            }
        });
    }
    pub fn operate(self: &Rc<Self>, region: Option<String>) {
        if self.busy.get() || !self.model.borrow().connection.operable() {
            return;
        }
        // Also serialize with other helper processes. Never hold a RefCell borrow
        // across an await or GTK callback.
        let lock = match super::operation_lock() {
            Ok(f) => f,
            Err(e) => {
                self.error(&e.to_string());
                return;
            }
        };
        let disconnect = region.is_none()
            && matches!(
                self.model.borrow().connection,
                Connection::Connected | Connection::Interrupted
            );
        self.start_operation(region, disconnect, Rc::new(lock));
    }
    pub fn can_cancel(&self) -> bool {
        matches!(
            self.model.borrow().connection,
            Connection::Connecting | Connection::Reconnecting
        ) && self
            .operation
            .borrow()
            .as_ref()
            .is_none_or(|operation| !operation.disconnect)
    }
    pub fn cancel(self: &Rc<Self>) {
        if !self.can_cancel() {
            return;
        }
        let operation = self.operation.borrow_mut().take();
        let lock = if let Some(operation) = operation {
            // Retain the lock while replacing the connect task. Dropping the
            // command future terminates its CLI process; disconnect also tells
            // the daemon to stop the connection attempt.
            operation.cancel()
        } else {
            match super::operation_lock() {
                Ok(lock) => Rc::new(lock),
                Err(e) => {
                    self.error(&e.to_string());
                    return;
                }
            }
        };
        self.pending_toggle.set(false);
        self.start_operation(None, true, lock);
    }
    fn start_operation(
        self: &Rc<Self>,
        region: Option<String>,
        disconnect: bool,
        lock: Rc<fs::File>,
    ) {
        let cancelling = disconnect && self.can_cancel();
        self.cancel_completed.set(false);
        self.busy.set(true);
        // Invalidate status requests that started before this operation.
        self.generation.set(self.generation.get() + 1);
        self.network_event(Event::Vpn(
            Provider::Express,
            if disconnect {
                Phase::Disconnecting
            } else {
                Phase::Connecting
            },
        ));
        {
            let mut m = self.model.borrow_mut();
            m.error.clear();
            m.connection = if disconnect {
                Connection::Disconnecting
            } else {
                Connection::Connecting
            };
            m.observed = None;
        }
        let this = self.clone();
        let held_lock = lock.clone();
        let task = glib::MainContext::default().spawn_local(async move {
            let args = if disconnect {
                vec!["disconnect"]
            } else if let Some(id) = region.as_deref() {
                vec!["connect", id]
            } else {
                vec!["connect"]
            };
            let result = backend::cli(&args).await;
            // Keep the lock through CLI completion, including failures/timeouts.
            this.operation.borrow_mut().take();
            drop(held_lock);
            this.busy.set(false);
            this.cancel_completed.set(cancelling && result.is_ok());
            if let Err(e) = result {
                this.network_event(Event::Vpn(Provider::Express, Phase::Unknown));
                this.error(&e);
            }
            this.refresh();
        });
        self.operation.replace(Some(Operation {
            task,
            lock,
            disconnect,
        }));
        self.publish();
    }
    pub fn error(&self, e: &str) {
        self.model.borrow_mut().error = e.into();
        self.publish();
    }
    pub fn monitor(self: &Rc<Self>, kind: &'static str) {
        let this = self.clone();
        glib::MainContext::default().spawn_local(async move {
            loop {
                let args: Vec<&OsStr> = ["expressvpnctl", "monitor", kind].into_iter().map(OsStr::new).collect();
                if let Ok(process) = gio::Subprocess::newv(&args, gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE) {
                    this.monitors.borrow_mut().push(process.clone());
                    if let Some(stdout) = process.stdout_pipe() {
                        let input = gio::DataInputStream::new(&stdout);
                        let mut previous=None;
                        while let Ok(Some(line)) = input.read_line_utf8_future(glib::Priority::DEFAULT).await {
                            if previous.as_ref()==Some(&line){continue}
                            previous=Some(line.clone());
                            if kind == "connectionstate" {
                                let mut m = this.model.borrow_mut();
                                let connection = Connection::parse(&line);
                                if connection != Connection::Connected { m.observed = None; }
                                else if m.connection != Connection::Connected { m.observed = Some(Instant::now()); }
                                m.connection = connection;
                                drop(m);
                                if !this.busy.get() {
                                    match connection {
                                        Connection::Connecting|Connection::Reconnecting=>this.network_event(Event::Vpn(Provider::Express,Phase::Connecting)),
                                        Connection::Disconnecting=>this.network_event(Event::Vpn(Provider::Express,Phase::Disconnecting)),
                                        _=>{}
                                    }
                                }
                            }
                            this.refresh();
                        }
                    }
                    process.force_exit();
                    let _ = process.wait_future().await;
                    this.monitors.borrow_mut().retain(|p| p != &process);
                }
                this.error("ExpressVPN monitor unavailable; retrying in 5 seconds. Check daemon/background mode.");
                glib::timeout_future(Duration::from_secs(5)).await;
            }
        });
    }
    pub fn stop(&self) {
        self.network_monitor.borrow_mut().take();
        for process in self.monitors.borrow().iter() {
            process.force_exit();
        }
    }
}

pub fn runtime() -> crate::common::Result<std::path::PathBuf> {
    let dir = std::path::PathBuf::from(std::env::var("XDG_RUNTIME_DIR")?).join("dotfiles-vpn");
    fs::create_dir_all(&dir)?;
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::{Operation, waybar_text};
    use gtk4::glib;
    use std::{cell::Cell, fs, rc::Rc};

    #[test]
    fn cancelling_operation_stops_completion_and_retains_lock() {
        let context = glib::MainContext::new();
        let _guard = context.acquire().unwrap();
        let file = tempfile::NamedTempFile::new().unwrap();
        let lock = Rc::new(file.reopen().unwrap());
        lock.try_lock().unwrap();
        let completed = Rc::new(Cell::new(false));
        let observed = completed.clone();
        let task = context.spawn_local(async move {
            observed.set(true);
        });
        let operation = Operation {
            task,
            lock,
            disconnect: false,
        };
        let retained_lock = operation.cancel();
        while context.pending() {
            context.iteration(false);
        }
        assert!(!completed.get(), "cancelled connect must not update state");
        let other = fs::File::open(file.path()).unwrap();
        assert!(
            other.try_lock().is_err(),
            "disconnect retains serialization"
        );
        drop(retained_lock);
        assert!(other.try_lock().is_ok());
    }

    #[test]
    fn waybar_shows_vpn_or_current_ip_location() {
        assert_eq!(
            waybar_text(Some("MM")),
            format!("🇲🇲 {}", super::super::ip::country_name("MM"))
        );
        assert_eq!(waybar_text(None), "󰒃 Offline");
        assert_eq!(waybar_text(Some("")), "󰒃 Offline");
    }
}
