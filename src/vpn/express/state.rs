use super::{
    backend::{self, Connection},
    config::Preferences,
    ip,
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
    pub info: Option<ip::PublicIp>,
    pub ip_message: String,
    pub error: String,
    pub regions: Vec<String>,
    pub regions_loading: bool,
    pub preferences: Preferences,
}
pub struct Controller {
    pub model: RefCell<Model>,
    pub busy: Cell<bool>,
    polling: Cell<bool>,
    pub opening: Cell<bool>,
    pub pending_toggle: Cell<bool>,
    pub generation: Cell<u64>,
    ip_serial: Cell<u64>,
    ip_task: RefCell<Option<glib::JoinHandle<()>>>,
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

impl Controller {
    pub fn new(app: &gtk4::Application) -> Rc<Self> {
        let (preferences, error) = match Preferences::load() {
            Ok(p) => (p, String::new()),
            Err(e) => (Preferences::default(), format!("Preferences: {e}")),
        };
        Rc::new(Self {
            model: RefCell::new(Model {
                connection: Connection::Unknown,
                region: String::new(),
                protocol: String::new(),
                observed: None,
                info: None,
                ip_message: "Not verified".into(),
                error,
                regions: vec![],
                regions_loading: false,
                preferences,
            }),
            busy: Cell::new(false),
            polling: Cell::new(false),
            opening: Cell::new(false),
            pending_toggle: Cell::new(false),
            generation: Cell::new(0),
            ip_serial: Cell::new(0),
            ip_task: RefCell::new(None),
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
        let address = m
            .info
            .as_ref()
            .map(|ip| ip.ip.to_string())
            .unwrap_or_else(|| m.ip_message.clone());
        let text = waybar_text(m.info.as_ref().and_then(|info| info.country.as_deref()));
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
    pub fn invalidate_ip(&self) {
        if let Some(task) = self.ip_task.borrow_mut().take() {
            task.abort();
        }
        self.ip_serial.set(self.ip_serial.get() + 1);
        let mut m = self.model.borrow_mut();
        m.info = None;
        m.ip_message = "Not verified after connection change".into();
    }
    pub fn refresh(self: &Rc<Self>) {
        self.generation.set(self.generation.get() + 1);
        let generation = self.generation.get();
        self.invalidate_ip();
        self.publish();
        let this = self.clone();
        glib::MainContext::default().spawn_local(async move {
            glib::timeout_future(Duration::from_millis(250)).await;
            if generation != this.generation.get() {
                return;
            }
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
            if generation != this.generation.get() {
                return;
            }
            match result {
                Ok((connection, region, protocol)) => {
                    let mut m = this.model.borrow_mut();
                    if connection == Connection::Connected {
                        if m.connection != connection || m.region != region {
                            m.observed = Some(Instant::now());
                        }
                    } else {
                        m.observed = None;
                    }
                    let was_unknown = m.connection == Connection::Unknown;
                    m.connection = connection;
                    m.region = region;
                    m.protocol = protocol;
                    if was_unknown && !this.busy.get() && !m.error.starts_with("Preferences:") {
                        m.error.clear();
                    }
                }
                Err(error) => {
                    let mut m = this.model.borrow_mut();
                    m.connection = Connection::Unknown;
                    m.region.clear();
                    m.protocol.clear();
                    m.observed = None;
                    m.error = error;
                }
            }
            this.publish();
            if this.pending_toggle.replace(false) {
                if this.model.borrow().connection.stable() {
                    this.operate(None);
                    return;
                }
                this.error("Cannot toggle VPN: connection state is unavailable.");
            }
            // Let routes settle, then verify that no newer monitor event arrived.
            glib::timeout_future(Duration::from_millis(1200)).await;
            if generation == this.generation.get() && this.model.borrow().connection.stable() {
                this.refresh_ip();
            }
        });
    }
    /// Fallback state synchronization for CLI builds where `monitor` events
    /// are unavailable or do not report server switches reliably.
    pub fn poll_status(self: &Rc<Self>) {
        if self.busy.get() || self.polling.replace(true) {
            return;
        }
        let this = self.clone();
        glib::MainContext::default().spawn_local(async move {
            let result = async {
                let state = backend::cli(&["get", "connectionstate"]).await?;
                let connection = Connection::parse(&state);
                let mut region = backend::cli(&["get", "region"]).await?;
                let summary = backend::cli(&["status"]).await.unwrap_or_default();
                let protocol = summary
                    .lines()
                    .find_map(|line| line.strip_prefix("Protocol in use: ").map(str::to_owned))
                    .unwrap_or_default();
                if connection == Connection::Connected {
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
                Ok::<_, String>((connection, region, protocol))
            }
            .await;
            this.polling.set(false);
            match result {
                Ok((connection, region, protocol)) => {
                    let changed = {
                        let m = this.model.borrow();
                        m.connection != connection || m.region != region || m.protocol != protocol
                    };
                    if !changed {
                        return;
                    }
                    let address_changed = {
                        let m = this.model.borrow();
                        m.connection != connection || m.region != region
                    };
                    if address_changed {
                        this.invalidate_ip();
                    }
                    {
                        let mut m = this.model.borrow_mut();
                        if connection == Connection::Connected {
                            if m.connection != connection || m.region != region {
                                m.observed = Some(Instant::now());
                            }
                        } else {
                            m.observed = None;
                        }
                        m.connection = connection;
                        m.region = region;
                        m.protocol = protocol;
                        if !m.error.starts_with("Preferences:") {
                            m.error.clear();
                        }
                    }
                    this.publish();
                    if address_changed && connection.stable() && !this.busy.get() {
                        glib::timeout_future(Duration::from_millis(1200)).await;
                        if !this.busy.get() {
                            this.refresh_ip();
                        }
                    }
                }
                Err(error) => {
                    let changed = this.model.borrow().connection != Connection::Unknown;
                    if changed {
                        this.invalidate_ip();
                        let mut m = this.model.borrow_mut();
                        m.connection = Connection::Unknown;
                        m.region.clear();
                        m.protocol.clear();
                        m.observed = None;
                        m.error = error;
                        drop(m);
                        this.publish();
                    }
                }
            }
        });
    }
    pub fn refresh_ip(self: &Rc<Self>) {
        if !self.model.borrow().connection.stable()
            || self.busy.get()
            || self.model.borrow().ip_message == "Checking public IP…"
        {
            return;
        }
        self.ip_serial.set(self.ip_serial.get() + 1);
        let serial = self.ip_serial.get();
        let generation = self.generation.get();
        {
            let mut m = self.model.borrow_mut();
            m.info = None;
            m.ip_message = "Checking public IP…".into();
        }
        self.publish();
        let this = self.clone();
        let task = glib::MainContext::default().spawn_local(async move {
            let response = ip::fetch().await;
            if serial != this.ip_serial.get() || generation != this.generation.get() {
                return;
            }
            {
                let mut m = this.model.borrow_mut();
                match response {
                    Ok(ip) => {
                        m.info = Some(ip);
                    }
                    Err(e) => {
                        m.info = None;
                        m.ip_message = e;
                    }
                }
            }
            this.publish();
        });
        self.ip_task.replace(Some(task));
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
        self.busy.set(true);
        // Invalidate status requests that started before this operation.
        self.generation.set(self.generation.get() + 1);
        self.invalidate_ip();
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
            if result.is_ok()
                && let Some(id) = region
            {
                this.model.borrow_mut().preferences.used(&id);
                this.save();
            }
            this.refresh();
            if let Err(e) = result {
                this.error(&e);
            }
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
    pub fn save(&self) {
        if let Err(e) = self.model.borrow().preferences.save() {
            // Defer error reporting until the preferences borrow is dropped.
            eprintln!("Cannot save VPN preferences: {e}");
        }
    }
    pub fn favorite(&self, id: &str) {
        {
            let mut m = self.model.borrow_mut();
            if m.preferences.favorites.iter().any(|r| r == id) {
                m.preferences.favorites.retain(|r| r != id);
            } else {
                m.preferences.favorites.push(id.into());
            }
        }
        let result = self.model.borrow().preferences.save();
        if let Err(e) = result {
            self.error(&format!("Cannot save favorites: {e}"));
        } else {
            self.publish();
        }
    }
    pub fn load_regions(self: &Rc<Self>) {
        if self.model.borrow().regions_loading || !self.model.borrow().regions.is_empty() {
            return;
        }
        self.model.borrow_mut().regions_loading = true;
        self.publish();
        let this = self.clone();
        glib::MainContext::default().spawn_local(async move {
            let result = backend::cli(&["get", "regions"])
                .await
                .and_then(|s| backend::regions(&s));
            {
                let mut m = this.model.borrow_mut();
                m.regions_loading = false;
                match result {
                    Ok(regions) => m.regions = regions,
                    Err(e) => m.error = e,
                }
            }
            this.publish();
        });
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
                        while let Ok(Some(line)) = input.read_line_utf8_future(glib::Priority::DEFAULT).await {
                            if kind == "connectionstate" {
                                let mut m = this.model.borrow_mut();
                                let connection = Connection::parse(&line);
                                if connection != Connection::Connected { m.observed = None; }
                                else if m.connection != Connection::Connected { m.observed = Some(Instant::now()); }
                                m.connection = connection;
                            }
                            this.refresh();
                        }
                    }
                    process.force_exit();
                    let _ = process.wait_future().await;
                    this.monitors.borrow_mut().retain(|p| p != &process);
                }
                this.error("ExpressVPN monitor unavailable; retrying in 5 seconds. Check daemon/background mode.");
                this.refresh();
                glib::timeout_future(Duration::from_secs(5)).await;
            }
        });
    }
    pub fn stop(&self) {
        if let Some(task) = self.ip_task.borrow_mut().take() {
            task.abort();
        }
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
