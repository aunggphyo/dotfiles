use super::*;
use crate::workflows::{
    runtime,
    ssh::{
        connection,
        ui::{
            Backend, Event, HostItem, NeedMaster, Request, SecretText, SettingsPayload, VaultLocked,
        },
    },
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    path::PathBuf,
    sync::{Arc, Mutex},
};

type Worker = Arc<Mutex<Option<Backend>>>;
type Output<T> = std::result::Result<T, Problem>;
type Job = Box<dyn FnOnce(&mut Backend) -> Output<Event> + Send>;
type Reply = Box<dyn FnOnce(&Rc<Manager>, Output<()>)>;

#[derive(Debug)]
pub(super) enum Problem {
    Locked,
    Passphrase,
    Error(String),
}

impl From<Box<dyn std::error::Error>> for Problem {
    fn from(error: Box<dyn std::error::Error>) -> Self {
        if error.is::<VaultLocked>() || error.is::<NeedMaster>() {
            Self::Locked
        } else if error.is::<connection::NeedPassphrase>() {
            Self::Passphrase
        } else {
            Self::Error(error.to_string())
        }
    }
}

pub(super) struct Manager {
    pub window: gtk::ApplicationWindow,
    pub stack: gtk::Stack,
    pub hosts: hosts::Hosts,
    pub settings_page: gtk::Box,
    pub keys_page: gtk::Box,
    pub form: RefCell<Option<editor::Editor>>,
    pub entries: RefCell<Vec<HostItem>>,
    pub key_files: RefCell<Vec<String>>,
    pub key_refs: RefCell<BTreeSet<String>>,
    pub preferences: RefCell<Option<SettingsPayload>>,
    pub terminals: RefCell<Vec<(&'static str, &'static str)>>,
    pub unlocked: Cell<bool>,
    pub vault_exists: Cell<bool>,
    pub pending: RefCell<Option<Route>>,
    pub selected: RefCell<Option<String>>,
    pub closed: Cell<bool>,
    pub worker: Worker,
    pub sessions: sessions::Sessions,
    pub feedback: feedback::Feedback,
    pub(super) content: gtk::Box,
    pub(super) workspace: gtk::Overlay,
    backdrop: gtk::Box,
    pub(super) unlock_screen: unlock::Unlock,
    auth_ready: Cell<bool>,
    lock_pending: Cell<bool>,
    pub(super) prompt: RefCell<Option<gtk::Box>>,
    pub(super) chrome: workspace::Chrome,
    monitors: RefCell<Vec<gio::FileMonitor>>,
    watched: RefCell<Vec<(PathBuf, bool)>>,
    activity: RefCell<super::super::vault::Activity>,
    pending_timeout: Cell<Option<u64>>,
    busy: Cell<bool>,
    connecting: Cell<bool>,
    pub view_generation: Cell<u64>,
    refresh_pending: Cell<bool>,
    close_approved: Cell<bool>,
    close_pending: Cell<bool>,
    dialog_active: Cell<bool>,
    _appearance: Option<gio::Settings>,
}

impl Manager {
    pub fn new(app: &gtk::Application, route: Route) -> Rc<Self> {
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("SSH Manager")
            .icon_name(APP_ID)
            .build();
        window.add_css_class("ssh-manager");
        let display = gtk::prelude::WidgetExt::display(&window);
        let appearance = crate::workflows::appearance::settings();
        crate::icons::setup(&display);
        let css = gtk::CssProvider::new();
        gtk::style_context_add_provider_for_display(
            &display,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        let dark = appearance.as_ref().is_none_or(|settings| {
            settings.string(crate::workflows::appearance::KEY) != "prefer-light"
        });
        apply_palette(&css, dark);
        if let Some(appearance) = &appearance {
            appearance.connect_changed(
                Some(crate::workflows::appearance::KEY),
                move |appearance, _| {
                    apply_palette(
                        &css,
                        appearance.string(crate::workflows::appearance::KEY) != "prefer-light",
                    );
                },
            );
        }

        let prefs = workspace::Preferences::load();
        let sessions = sessions::Sessions::new();
        let chrome = workspace::Chrome::new(&sessions);
        window.set_titlebar(Some(&chrome.title));
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        content.set_vexpand(true);
        let feedback = feedback::Feedback::new(&window);
        let unlock_screen = unlock::Unlock::new();

        content.append(&chrome.sidebar);
        content.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        let stack = gtk::Stack::builder()
            .hexpand(true)
            .vexpand(true)
            .hhomogeneous(false)
            .vhomogeneous(false)
            .build();
        content.append(&stack);
        let hosts = hosts::Hosts::new(prefs.list);
        stack.add_named(&hosts.root, Some("hosts"));
        stack.add_named(&sessions.root, Some("sessions"));
        let settings_page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        stack.add_named(&scrolled(&settings_page), Some("settings"));
        let keys_page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        stack.add_named(&scrolled(&keys_page), Some("keys"));

        let workspace = gtk::Overlay::new();
        workspace.set_child(Some(&unlock_screen.root));
        window.set_child(Some(&workspace));
        let shade = gtk::Box::new(gtk::Orientation::Vertical, 0);
        shade.add_css_class("ssh-dialog-backdrop");
        let backdrop = shade;
        backdrop.set_visible(false);
        workspace.add_overlay(&backdrop);

        let this = Rc::new(Self {
            window,
            stack,
            hosts,
            sessions,
            settings_page,
            keys_page,
            feedback,
            content,
            workspace,
            backdrop,
            unlock_screen,
            auth_ready: Cell::new(false),
            lock_pending: Cell::new(false),
            prompt: Default::default(),
            chrome,
            worker: Default::default(),
            form: Default::default(),
            entries: Default::default(),
            key_files: Default::default(),
            key_refs: Default::default(),
            preferences: Default::default(),
            terminals: Default::default(),
            unlocked: Cell::new(false),
            vault_exists: Cell::new(false),
            pending: RefCell::new(Some(route)),
            selected: Default::default(),
            closed: Cell::new(false),
            monitors: Default::default(),
            watched: Default::default(),
            activity: Default::default(),
            pending_timeout: Cell::new(None),
            busy: Cell::new(false),
            connecting: Cell::new(false),
            view_generation: Cell::new(0),
            refresh_pending: Cell::new(false),
            close_approved: Cell::new(false),
            close_pending: Cell::new(false),
            dialog_active: Cell::new(false),
            _appearance: appearance,
        });
        this.page("hosts");
        this.hosts.bind(&this);
        this.bind();
        this.sessions.bind(&this);
        this.unlock_screen.bind(&this);
        this.chrome.bind(&this);

        this.refresh();
        this
    }

    fn track_input(self: &Rc<Self>, window: &impl IsA<gtk::Widget>) {
        use gtk::gdk::{EventType::*, ModifierType};
        let input = gtk::EventControllerLegacy::new();
        // Observe before VTE consumes keys, including events in native popovers.
        input.set_propagation_phase(gtk::PropagationPhase::Capture);
        input.set_propagation_limit(gtk::PropagationLimit::None);
        let weak = Rc::downgrade(self);
        input.connect_event(move |_, event| {
            let kind = event.event_type();
            let dragging = kind == MotionNotify
                && event.modifier_state().intersects(
                    ModifierType::BUTTON1_MASK
                        | ModifierType::BUTTON2_MASK
                        | ModifierType::BUTTON3_MASK,
                );
            if (dragging
                || matches!(
                    kind,
                    KeyPress
                        | ButtonPress
                        | ButtonRelease
                        | Scroll
                        | TouchBegin
                        | TouchUpdate
                        | TouchEnd
                        | TouchpadSwipe
                        | TouchpadPinch
                        | DropStart
                ))
                && let Some(manager) = weak.upgrade()
            {
                manager.activity.borrow().record();
            }
            glib::Propagation::Proceed
        });
        window.add_controller(input);
    }

    fn bind(self: &Rc<Self>) {
        self.track_input(&self.window);
        self.window.connect_close_request({
            let weak = Rc::downgrade(self);
            move |_| {
                let Some(this) = weak.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                if this.dialog_active.get() {
                    return glib::Propagation::Stop;
                }
                if this.busy.get() {
                    this.close_pending.set(true);
                    return glib::Propagation::Stop;
                }
                if !this.close_approved.get() && this.has_draft() {
                    this.discard(|this| {
                        this.close_approved.set(true);
                        this.window.close();
                    });
                    return glib::Propagation::Stop;
                }
                if this.sessions.request_close(&this) {
                    this.close_approved.set(false);
                    return glib::Propagation::Stop;
                }
                this.closed.set(true);
                this.clear_editor();
                this.unlock_screen.clear();
                glib::Propagation::Proceed
            }
        });
        let shortcuts = gtk::ShortcutController::new();
        shortcuts.set_scope(gtk::ShortcutScope::Managed);
        for (trigger, route) in [
            ("F3", Route::Add),
            ("<Control>n", Route::Add),
            ("F4", Route::Vault),
            ("<Control>l", Route::Vault),
            ("F9", Route::Settings),
            ("<Control>comma", Route::Settings),
        ] {
            let weak = Rc::downgrade(self);
            let action = gtk::CallbackAction::new(move |_, _| {
                if weak
                    .upgrade()
                    .is_some_and(|m| m.dialog_active.get() || m.sessions.root.is_mapped())
                {
                    return glib::Propagation::Proceed;
                }
                if let Some(this) = weak.upgrade()
                    && this.unlocked.get()
                {
                    this.navigate(route.clone());
                }
                glib::Propagation::Stop
            });
            shortcuts.add_shortcut(gtk::Shortcut::new(
                gtk::ShortcutTrigger::parse_string(trigger),
                Some(action),
            ));
        }
        for (trigger, kind) in [
            ("F2", 0),
            ("F5", 1),
            ("<Control>d", 1),
            ("F8", 2),
            ("<Control>Delete", 2),
        ] {
            let weak = Rc::downgrade(self);
            let action = gtk::CallbackAction::new(move |_, _| {
                if weak
                    .upgrade()
                    .is_some_and(|m| m.dialog_active.get() || m.sessions.root.is_mapped())
                {
                    return glib::Propagation::Proceed;
                }
                if let Some(this) = weak.upgrade() {
                    let selected = this.selected.borrow().clone();
                    if let Some(name) = selected {
                        let route = match kind {
                            0 => Route::Edit(name),
                            1 => Route::Duplicate(name),
                            _ => Route::Delete(name),
                        };
                        this.navigate(route);
                    }
                }
                glib::Propagation::Stop
            });
            shortcuts.add_shortcut(gtk::Shortcut::new(
                gtk::ShortcutTrigger::parse_string(trigger),
                Some(action),
            ));
        }
        let weak = Rc::downgrade(self);
        shortcuts.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("<Control><Shift>t"),
            Some(gtk::CallbackAction::new(move |_, _| {
                if let Some(m) = weak.upgrade()
                    && m.unlocked.get()
                    && !m.busy.get()
                    && !m.dialog_active.get()
                {
                    m.sessions.new_terminal(&m);
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            })),
        ));
        self.window.add_controller(shortcuts);

        let action = gio::SimpleAction::new("vault-expired", None);
        let weak = Rc::downgrade(self);
        action.connect_activate(move |_, _| {
            // Delivery through the GTK queue can outlive the unlock that expired.
            if let Some(this) = weak.upgrade()
                && !this.activity.borrow().unlocked()
            {
                this.lock();
            }
        });
        self.window.add_action(&action);
    }

    pub fn present(&self, warm: bool) {
        self.window.unminimize();
        self.window.present();
        if !self.unlocked.get() {
            self.unlock_screen.password.grab_focus();
        }
        if !warm || std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
            return;
        }
        // Explicit invocation can restore a manager on another Hyprland workspace.
        // Match the exact app id and process before asking the compositor to focus it.
        gio::glib::spawn_future_local(async {
            let _ = gio::spawn_blocking(|| {
                if let Ok(clients) = runtime::hypr(&["clients"])
                    && let Some(address) = clients
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|c| {
                            c["class"] == APP_ID
                                && c["pid"] == std::process::id()
                                && c["title"] == "SSH Manager"
                                && c["mapped"] == true
                        })
                        .and_then(|c| c["address"].as_str())
                        .filter(|addr| {
                            addr.strip_prefix("0x").is_some_and(|s| {
                                !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit())
                            })
                        })
                {
                    let window = runtime::lua(&format!("address:{address}"));
                    let _ = runtime::eval(&format!(
                        "hl.dispatch(hl.dsp.focus({{ window = {window} }}))"
                    ));
                }
            })
            .await;
        });
    }

    pub fn page(&self, name: &str) {
        self.stack.set_visible_child_name(name);
        self.chrome.select(name, self.unlocked.get());
        self.sessions.set_active_view(name == "sessions");
    }

    pub(super) fn hosts_home(&self) {
        self.close_inspector();
        self.page("hosts");
        self.hosts.search.grab_focus();
    }

    pub(super) fn has_draft(&self) -> bool {
        self.form
            .borrow()
            .as_ref()
            .is_some_and(editor::Editor::dirty)
    }

    pub fn navigate(self: &Rc<Self>, route: Route) {
        if self.busy.get() || self.dialog_active.get() || !self.unlocked.get() {
            self.pending.replace(Some(route));
            return;
        }
        if self.has_draft()
            && route == Route::Hosts
            && self.stack.visible_child_name().as_deref() == Some("hosts")
        {
            return;
        }
        self.discard(move |this| this.route(route));
    }

    pub fn discard(self: &Rc<Self>, after: impl FnOnce(&Rc<Self>) + 'static) {
        if !self.has_draft() {
            after(self);
            return;
        }
        self.confirm(
            "Discard unsaved host changes?",
            Confirmation::Discard,
            move |this| {
                this.form.take();
                this.show_selected(false);
                after(this);
            },
        );
    }

    fn route(self: &Rc<Self>, route: Route) {
        match route {
            Route::Hosts => self.page("hosts"),
            Route::Help => {
                if self.stack.child_by_name("help").is_none() {
                    self.stack.add_named(&help::page(self), Some("help"));
                }
                self.page("help");
            }
            Route::Sessions if !self.sessions.has_tabs() => self.hosts_home(),
            Route::Sessions => {
                self.page("sessions");
                self.sessions.focus();
            }
            Route::Add => {
                self.page("hosts");
                self.open_editor(None, false, true);
            }
            Route::Edit(ref name) | Route::Duplicate(ref name) => {
                let duplicate = matches!(route, Route::Duplicate(_));
                self.page("hosts");
                let host = self
                    .entries
                    .borrow()
                    .iter()
                    .find(|host| host.name == *name)
                    .cloned();
                if let Some(host) = host {
                    self.hosts.reveal(self, name);
                    self.open_editor(Some(host), duplicate, true);
                } else {
                    self.message("SSH host not found");
                }
            }
            Route::Delete(name) => {
                self.page("hosts");
                self.delete(name);
            }
            Route::Import => {
                self.page("hosts");
                self.import_config();
            }
            Route::Keys | Route::ImportKey => {
                self.page("keys");
                self.load_keys();
                if route == Route::ImportKey {
                    self.import_key();
                }
            }
            Route::Settings | Route::Vault => {
                self.page("settings");
                self.render_settings();
                if route == Route::Vault {
                    self.focus_vault();
                }
            }
        }
    }

    pub fn is_busy(&self) -> bool {
        self.busy.get()
    }

    pub fn refresh(self: &Rc<Self>) {
        if self.busy.get() {
            self.refresh_pending.set(true);
            return;
        }
        self.manage(Request::Refresh, |_, _| {});
    }

    pub fn manage(
        self: &Rc<Self>,
        request: Request,
        after: impl FnOnce(&Rc<Self>, Output<()>) + 'static,
    ) {
        let notice = match &request {
            Request::SaveHost { .. } => Some(Notice::Host),
            Request::DeleteHost { .. } => Some(Notice::Deleted),
            Request::SaveSettings { .. } => Some(Notice::Settings),
            Request::ChangeMaster { .. } => Some(Notice::Master),
            _ => None,
        };
        self.run_operation(
            notice,
            Box::new(move |backend| backend.manage(request).map_err(Into::into)),
            Box::new(after),
        );
    }

    pub fn operation(
        self: &Rc<Self>,
        notice: Notice,
        job: impl FnOnce(&mut Backend) -> Output<Event> + Send + 'static,
        after: impl FnOnce(&Rc<Self>, Output<()>) + 'static,
    ) {
        if !self.unlocked.get() {
            return;
        }
        self.run_operation(
            Some(notice),
            Box::new(move |backend| {
                backend.refresh()?;
                backend.require_unlocked()?;
                job(backend)
            }),
            Box::new(after),
        );
    }

    fn run_operation(self: &Rc<Self>, notice: Option<Notice>, job: Job, after: Reply) {
        if self.busy.replace(true) {
            return;
        }
        let this = self.clone();
        let worker = self.worker.clone();
        let window = glib::SendWeakRef::from(self.window.downgrade());
        glib::spawn_future_local(async move {
            let work = gio::spawn_blocking(move || {
                let mut slot = worker.lock().expect("SSH worker");
                if slot.is_none() {
                    *slot = Some(Backend::new(Arc::new(move || {
                        let window = window.clone();
                        glib::idle_add_once(move || {
                            if let Some(window) = window.upgrade() {
                                gio::prelude::ActionGroupExt::activate_action(
                                    &window,
                                    "vault-expired",
                                    None,
                                );
                            }
                        });
                    }))?);
                }
                let backend = slot.as_mut().expect("SSH backend");
                let event = job(backend);
                let authenticated = backend.index().ok();
                Ok::<_, Problem>((
                    event,
                    backend.activity(),
                    authenticated.is_some(),
                    authenticated
                        .map(|index| index.identities.clone())
                        .unwrap_or_default(),
                    authenticated
                        .map(|_| connection::available_terminals())
                        .unwrap_or_default(),
                ))
            })
            .await
            .unwrap_or_else(|_| Err(Problem::Error("SSH worker stopped".into())));
            this.busy.set(false);
            if this.lock_pending.replace(false) {
                this.manage(Request::Lock, |_, _| {});
                return;
            }
            let result = work.and_then(|(event, activity, authenticated, key_refs, terminals)| {
                this.activity.replace(activity);
                if !authenticated && this.unlocked.get() && event.is_err() {
                    this.show_lock();
                    this.refresh_pending.set(true);
                    return Err(Problem::Locked);
                }
                event.map(|event| this.update(event, key_refs, terminals))
            });
            match &result {
                Err(Problem::Locked) => {
                    this.show_lock();
                    this.refresh();
                }
                Err(Problem::Error(_)) | Ok(()) if notice.is_some() => {
                    notice.unwrap().report(&this, result.is_ok())
                }
                Err(Problem::Error(message)) if !this.unlocked.get() => {
                    this.unlock_screen.message(message)
                }
                Err(Problem::Error(_)) => this
                    .feedback
                    .error("Refresh failed", "Unable to refresh local SSH data."),
                _ => {}
            }
            after(&this, result);
            this.flush_timeout();
            if this.close_pending.replace(false) && !this.dialog_active.get() {
                this.window.close();
            }
            if this.refresh_pending.replace(false) && !this.closed.get() {
                this.refresh();
            }
            this.handle_pending();
        });
    }

    fn handle_pending(self: &Rc<Self>) {
        if !self.busy.get()
            && !self.dialog_active.get()
            && self.unlocked.get()
            && let Some(route) = self.pending.take()
        {
            self.navigate(route);
        }
    }

    pub(super) fn select_timeout(self: &Rc<Self>, seconds: u64) {
        self.pending_timeout.set(Some(seconds));
        self.flush_timeout();
    }

    fn flush_timeout(self: &Rc<Self>) {
        if self.busy.get() || !self.unlocked.get() || self.closed.get() {
            return;
        }
        let Some(seconds) = self.pending_timeout.get() else {
            return;
        };
        self.operation(
            Notice::Settings,
            move |backend| Ok(backend.set_timeout(seconds)?),
            move |this, result| {
                if this.pending_timeout.get() == Some(seconds) {
                    this.pending_timeout.take();
                    if result.is_err() {
                        this.refresh();
                    }
                }
            },
        );
    }

    pub fn lock(self: &Rc<Self>) {
        if !self.unlocked.get() {
            return;
        }
        self.show_lock();
        if self.busy.get() {
            self.lock_pending.set(true);
        } else {
            self.manage(Request::Lock, |_, _| {});
        }
    }

    fn show_lock(self: &Rc<Self>) {
        if !self.unlocked.replace(false) {
            return;
        }
        self.view_generation
            .set(self.view_generation.get().wrapping_add(1));
        if self.stack.visible_child_name().as_deref() == Some("sessions")
            && self.pending.borrow().is_none()
        {
            self.pending.replace(Some(Route::Sessions));
        }
        self.sessions.lock();
        self.workspace.set_child(Some(&self.unlock_screen.root));
        self.dismiss_prompt();
        self.clear_editor();
        self.hosts.show_details(false);
        self.entries.take();
        self.selected.take();
        self.hosts.search.set_text("");
        self.hosts.sync(self);
        self.key_files.take();
        self.key_refs.take();
        self.pending_timeout.take();
        self.preferences.take();
        self.terminals.take();
        clear(&self.keys_page);
        clear(&self.settings_page);
        self.page("hosts");
        self.unlock_screen.clear();
        self.unlock_screen.password.grab_focus();
    }

    fn update(
        self: &Rc<Self>,
        event: Event,
        key_refs: BTreeSet<String>,
        terminals: Vec<(&'static str, &'static str)>,
    ) {
        let Event::State {
            vault_exists,
            unlocked,
            vault_path,
            config_files,
            config_dirs,
            key_files,
            settings,
            hosts,
            ..
        } = event
        else {
            return;
        };
        self.vault_exists.set(vault_exists);
        self.auth_ready.set(true);
        self.watch(PathBuf::from(vault_path), config_files, config_dirs);
        let Some(mut settings) = settings.filter(|_| unlocked) else {
            self.show_lock();
            self.unlock_screen.setup(!vault_exists);
            self.unlock_screen.set_ready(true);
            return;
        };

        let opening = !self.unlocked.replace(true);
        // Keep the latest choice visible across in-flight replies. Saving just
        // this preference must not rebuild the form and discard other edits.
        if let Some(seconds) = self.pending_timeout.get() {
            settings.auto_lock_seconds = seconds;
            if let Some(previous) = self.preferences.borrow_mut().as_mut() {
                previous.auto_lock_seconds = seconds;
            }
        }
        let prefs_changed = self.preferences.borrow().as_ref() != Some(&settings)
            || *self.terminals.borrow() != terminals;
        self.sessions.configure(&settings.embedded);
        self.preferences.replace(Some(settings));
        self.terminals.replace(terminals);
        let keys_changed =
            *self.key_files.borrow() != key_files || *self.key_refs.borrow() != key_refs;
        self.key_files.replace(key_files);
        self.key_refs.replace(key_refs);
        let hosts_changed = *self.entries.borrow() != hosts;
        self.entries.replace(hosts);
        if opening {
            self.unlock_screen.clear();
            self.unlock_screen.message("");
            self.resize_workspace(self.window.width());
            self.workspace.set_child(Some(&self.content));
            self.page("hosts");
        }
        if opening || hosts_changed {
            let entries = self.entries.borrow();
            // Refresh only an explicit selection. Never substitute the first
            // host when unlocking or when the selected host disappears.
            self.selected
                .borrow_mut()
                .take_if(|name| opening || !entries.iter().any(|host| &host.name == name));
            drop(entries);
            self.hosts.sync(self);
        }
        if opening || self.form.borrow().is_none() || (hosts_changed && !self.has_draft()) {
            self.show_selected(false);
        }
        if opening {
            self.hosts.search.grab_focus();
        }
        match self.stack.visible_child_name().as_deref() {
            Some("settings") if prefs_changed => self.render_settings(),
            Some("keys") if keys_changed => self.load_keys(),
            _ => {}
        }
    }

    fn watch(self: &Rc<Self>, vault: PathBuf, files: Vec<PathBuf>, directories: Vec<PathBuf>) {
        let mut paths = vec![(vault, false)];
        paths.extend(files.into_iter().map(|path| (path, false)));
        paths.extend(directories.into_iter().map(|path| (path, true)));
        if *self.watched.borrow() == paths {
            return;
        }
        self.watched.replace(paths.clone());
        self.monitors.borrow_mut().clear();
        for (path, directory) in paths {
            let file = gio::File::for_path(path);
            let flags = gio::FileMonitorFlags::WATCH_MOVES;
            let monitor = if directory {
                file.monitor_directory(flags, gio::Cancellable::NONE)
            } else {
                file.monitor_file(flags, gio::Cancellable::NONE)
            };
            if let Ok(monitor) = monitor {
                let weak = Rc::downgrade(self);
                monitor.connect_changed(move |_, _, _, event| {
                    if event != gio::FileMonitorEvent::Changed
                        && let Some(this) = weak.upgrade()
                    {
                        this.refresh();
                    }
                });
                self.monitors.borrow_mut().push(monitor);
            }
        }
    }

    pub fn message(&self, text: &'static str) {
        self.feedback.error("SSH Manager", text);
    }

    pub fn confirm(
        self: &Rc<Self>,
        message: &str,
        kind: Confirmation,
        after: impl FnOnce(&Rc<Self>) + 'static,
    ) {
        // Exit can also be requested from the lock screen with live sessions.
        if (kind != Confirmation::Exit && !self.unlocked.get()) || self.dialog_active.get() {
            return;
        }
        let body = padded();
        let text = label(message);
        text.set_wrap(true);
        text.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        text.set_max_width_chars(46);
        body.append(&text);
        let (title, glyph, submit) = kind.labels();
        let dialog = dialog::Dialog::new(
            &self.workspace,
            &body,
            title,
            glyph,
            submit,
            dialog::Kind::Confirmation,
        );
        dialog
            .panel
            .update_relation(&[gtk::accessible::Relation::DescribedBy(&[text.upcast_ref()])]);
        self.present_dialog(dialog, kind == Confirmation::Exit, after);
    }

    pub fn prompt(
        self: &Rc<Self>,
        kind: dialog::Kind,
        title: &str,
        glyph: &'static str,
        body: &gtk::Box,
        submit: &str,
        after: impl FnOnce(&Rc<Self>) + 'static,
    ) {
        if !self.unlocked.get() || self.dialog_active.get() {
            return;
        }
        let dialog = dialog::Dialog::new(&self.workspace, body, title, glyph, submit, kind);
        self.present_dialog(dialog, false, after);
    }

    fn present_dialog(
        self: &Rc<Self>,
        dialog: dialog::Dialog,
        allow_locked: bool,
        after: impl FnOnce(&Rc<Self>) + 'static,
    ) {
        let origin = gtk::prelude::GtkWindowExt::focus(&self.window).map(|w| w.downgrade());
        self.prompt.replace(Some(dialog.panel.clone()));
        gtk::prelude::GtkWindowExt::set_focus(&self.window, gtk::Widget::NONE);
        self.set_modal(true);
        self.workspace.add_overlay(&dialog.panel);
        let after = Rc::new(RefCell::new(Some(after)));
        for (button, accepted) in [(&dialog.cancel, false), (&dialog.accept, true)] {
            let weak = Rc::downgrade(self);
            let panel = dialog.panel.downgrade();
            let origin = origin.clone();
            let after = after.clone();
            button.connect_clicked(move |_| {
                let Some(this) = weak.upgrade() else { return };
                let Some(panel) = panel.upgrade() else { return };
                if this.prompt.borrow().as_ref() != Some(&panel) {
                    return;
                }
                this.dismiss_prompt();
                if let Some(widget) = origin.as_ref().and_then(|w| w.upgrade())
                    && widget.is_mapped()
                    && widget.is_sensitive()
                {
                    widget.grab_focus();
                }
                if accepted
                    && (allow_locked || this.unlocked.get())
                    && let Some(after) = after.take()
                {
                    after(&this);
                }
                this.handle_pending();
            });
        }
        if dialog.confirmation {
            dialog.cancel.grab_focus();
        } else {
            dialog.panel.child_focus(gtk::DirectionType::TabForward);
        }
    }

    fn set_modal(&self, active: bool) {
        // Keep the background palette intact. Only the overlay dims it.
        self.dialog_active.set(active);
        self.backdrop.set_visible(active);
        for widget in [
            self.content.upcast_ref::<gtk::Widget>(),
            self.unlock_screen.root.upcast_ref(),
            self.chrome.title.upcast_ref(),
        ] {
            widget.set_can_focus(!active);
            widget.set_can_target(!active);
        }
    }

    fn dismiss_prompt(&self) {
        if let Some(panel) = self.prompt.take() {
            gtk::prelude::GtkWindowExt::set_focus(&self.window, gtk::Widget::NONE);
            panel.set_visible(false);
            self.workspace.remove_overlay(&panel);
            self.set_modal(false);
        }
    }

    pub fn secrets(
        self: &Rc<Self>,
        title: &str,
        fields: &[&str],
        submit: &str,
        after: impl FnOnce(&Rc<Self>, Vec<SecretText>) + 'static,
    ) {
        let body = padded();
        let inputs = fields
            .iter()
            .map(|name| {
                let input = gtk::PasswordEntry::builder().show_peek_icon(true).build();
                body.append(&field(name, &input));
                input
            })
            .collect::<Vec<_>>();
        self.prompt(
            dialog::Kind::Form,
            title,
            "key-round",
            &body,
            submit,
            move |this| {
                let values = inputs
                    .iter()
                    .map(|input| SecretText::new(&input.text()))
                    .collect();
                for input in &inputs {
                    input.set_text("");
                }
                after(this, values);
            },
        );
    }

    pub fn submit_unlock(self: &Rc<Self>) {
        if self.unlocked.get() || self.busy.get() || !self.auth_ready.get() {
            return;
        }
        let screen = &self.unlock_screen;
        let master = SecretText::new(&screen.password.text());
        let confirm =
            (!self.vault_exists.get()).then(|| SecretText::new(&screen.confirmation.text()));
        screen.clear();
        screen.set_ready(false);
        self.manage(Request::Unlock { master, confirm }, |this, result| {
            if result.is_err() {
                this.unlock_screen.set_ready(true);
                this.unlock_screen.password.grab_focus();
            }
        });
    }

    pub fn choose_file(
        self: &Rc<Self>,
        title: &str,
        save: bool,
        after: impl FnOnce(&Rc<Self>, PathBuf) + 'static,
    ) {
        self.file_dialog(title, save.then_some("arch-ssh-backup.json"), after)
    }
    #[allow(deprecated)]
    pub fn file_dialog(
        self: &Rc<Self>,
        title: &str,
        filename: Option<&str>,
        after: impl FnOnce(&Rc<Self>, PathBuf) + 'static,
    ) {
        let save = filename.is_some();
        // A local GTK chooser works with process dump protection. The desktop
        // portal cannot inspect a non-dumpable process under /proc.
        let chooser = gtk::FileChooserWidget::new(if save {
            gtk::FileChooserAction::Save
        } else {
            gtk::FileChooserAction::Open
        });

        if let Ok(home) = crate::common::home() {
            let _ = chooser.set_current_folder(Some(&gio::File::for_path(home)));
        }
        if let Some(filename) = filename {
            chooser.set_current_name(filename);
        }
        let body = padded();
        body.append(&chooser);
        self.prompt(
            dialog::Kind::Chooser,
            title,
            if save { "file-output" } else { "folder-open" },
            &body,
            if save { "Export" } else { "Select file" },
            move |this| {
                if let Some(path) = chooser.file().and_then(|file| file.path()) {
                    after(this, path);
                } else {
                    this.message("Choose a local file.");
                }
            },
        );
    }

    pub fn connect_host(self: &Rc<Self>, name: String) {
        if !self.unlocked.get() {
            return;
        }
        if self
            .preferences
            .borrow()
            .as_ref()
            .is_some_and(|p| p.embedded.mode == super::super::vault::ConnectionMode::External)
        {
            self.connect_external(name, None);
        } else {
            self.discard(move |m| m.sessions.open(m, name, None));
        }
    }

    pub fn connect_external(self: &Rc<Self>, name: String, passphrase: Option<SecretText>) {
        if !self.unlocked.get() || self.connecting.replace(true) {
            return;
        }
        let this = self.clone();
        let worker = self.worker.clone();
        let connect_name = name.clone();
        let generation = self.view_generation.get();
        let (reader, writer) = match std::os::unix::net::UnixStream::pair() {
            Ok(pair) => pair,
            Err(_) => {
                self.connecting.set(false);
                self.feedback.connection_failed();
                return;
            }
        };
        let event_fd: std::os::fd::OwnedFd = reader.into();
        let stream = gio::Socket::from_fd(event_fd).expect("connection status socket");
        let input = stream.connection_factory_create_connection().input_stream();
        let task = gio::spawn_blocking(move || {
            let connection = worker
                .lock()
                .expect("SSH worker")
                .as_mut()
                .ok_or_else(|| Problem::Error("SSH Manager is loading".into()))?
                .prepare_connect(&connect_name, passphrase)?;
            let mut writer = writer;
            connection
                .launch_independent(Box::new(move || {
                    use std::io::Write;
                    let _ = writer.write_all(&[1]);
                }))
                .map_err(Problem::from)
        });
        glib::spawn_future_local(async move {
            let launched = input
                .read_bytes_future(1, glib::Priority::DEFAULT)
                .await
                .ok()
                .and_then(|bytes| bytes.as_ref().first().copied());
            if launched.is_some() {
                this.connecting.set(false);
                return;
            }
            let result = task
                .await
                .unwrap_or_else(|_| Err(Problem::Error("SSH connection worker stopped".into())));
            this.connecting.set(false);
            if this.closed.get() || this.view_generation.get() != generation {
                return;
            }
            match result {
                Err(Problem::Locked) => {
                    this.show_lock();
                    this.refresh();
                }
                Err(Problem::Passphrase) => {
                    this.secrets(
                        "Unlock SSH key",
                        &["Key passphrase"],
                        "Connect",
                        move |this, mut values| this.connect_external(name, values.pop()),
                    );
                }
                Err(Problem::Error(_)) => this.feedback.connection_failed(),
                Ok(()) => this.refresh(),
            }
        });
    }
}

pub(super) fn apply_palette(provider: &gtk::CssProvider, dark: bool) {
    let fallback = if dark {
        [
            "#1c1c1e", "#e4e4e7", "#929295", "#373739", "#242426", "#f0f0f2", "#d59a9e", "#38383a",
            "#f0f0f2",
        ]
    } else {
        [
            "#f6f6f7", "#252529", "#616168", "#cdccd1", "#ededf0", "#18181b", "#a13346", "#d4d4da",
            "#242429",
        ]
    };
    const ROLES: [&str; 9] = [
        "surface",
        "text",
        "muted",
        "border",
        "hover",
        "hoverText",
        "error",
        "hoverBorder",
        "accent",
    ];
    let load = move |colors: [&str; ROLES.len()], provider: &gtk::CssProvider| {
        let mut css = String::new();
        for (role, color) in ROLES.into_iter().zip(colors) {
            css.push_str(&format!("@define-color ssh_{role} {color};\n"));
        }
        let states = if dark {
            [
                "#2c2c2e", "#323234", "#38383a", "#606063", "#292224", "#39292c",
            ]
        } else {
            [
                "#e5e5e7", "#dcdcdf", "#d4d4d7", "#87878b", "#f5eaeb", "#eedbdd",
            ]
        };
        for (name, color) in [
            "over",
            "selected",
            "pressed",
            "disabled",
            "danger",
            "dangerHover",
        ]
        .into_iter()
        .zip(states)
        {
            css.push_str(&format!("@define-color ssh_{name} {color};\n"));
        }
        // GTK 4.12 does not support CSS custom properties.
        css.push_str(
            &include_str!("style.css")
                .replace("var(--rail)", &format!("{}px", segments::RAIL))
                .replace("var(--divider)", &format!("{}px", segments::DIVIDER))
                .replace("var(--motion)", "120ms ease-out")
                .replace("var(--bar)", "38px")
                .replace("var(--input-action)", "30px")
                .replace("var(--radius-segment)", "0px")
                .replace("var(--radius-control)", "4px")
                .replace("var(--radius-popover)", "6px")
                .replace("var(--radius-window)", "8px"),
        );
        provider.load_from_string(&css);
    };
    load(fallback, provider);
    let provider = provider.clone();
    glib::spawn_future_local(async move {
        let palette = gio::spawn_blocking(|| {
            runtime::config()
                .ok()
                .and_then(|path| crate::desktop::popup_palette(&path.join("waybar/style.css")).ok())
        })
        .await;
        if let Ok(Some(palette)) = palette {
            let colors = std::array::from_fn(|index| {
                palette[ROLES[index]]
                    .as_str()
                    .filter(|value| {
                        value.len() == 9
                            && value.starts_with('#')
                            && value[1..].bytes().all(|b| b.is_ascii_hexdigit())
                    })
                    .map_or(fallback[index].to_string(), |value| {
                        format!("#{}", &value[3..])
                    })
            });
            let colors: [String; ROLES.len()] = colors;
            // A stale generated Waybar palette can lag an appearance switch.
            if let Ok(surface) = gtk::gdk::RGBA::parse(&colors[0])
                && (surface.red() + surface.green() + surface.blue() < 1.5) == dark
            {
                load(
                    std::array::from_fn(|index| colors[index].as_str()),
                    &provider,
                );
            }
        }
    });
}

#[cfg(test)]
#[test]
#[ignore = "requires a GTK display and isolated SSH Manager test home"]
fn dialog_lifecycle() {
    use std::time::Duration;
    assert_eq!(
        std::env::var("HOME").unwrap(),
        std::env::var("ARCH_SSH_GUI_FIXTURE").unwrap()
    );
    gtk::init().unwrap();
    let app = gtk::Application::new(None::<&str>, gio::ApplicationFlags::NON_UNIQUE);
    app.register(gio::Cancellable::NONE).unwrap();
    glib::MainContext::default().block_on(async {
        let m = Manager::new(&app, Route::Sessions);
        for _ in 0..250 {
            if !m.is_busy() {
                break;
            }
            glib::timeout_future(Duration::from_millis(20)).await;
        }
        assert!(!m.is_busy());
        m.unlocked.set(true);
        m.pending.take();
        m.workspace.set_child(Some(&m.content));
        m.window.present();
        m.page("hosts");
        m.hosts.search.grab_focus();
        glib::timeout_future(Duration::from_millis(150)).await;
        let origin = gtk::prelude::GtkWindowExt::focus(&m.window);
        let active = || m.prompt.borrow().clone().unwrap();
        let footer = |w: &gtk::Box| w.last_child().unwrap();
        let accept = |w: &gtk::Box| {
            footer(w)
                .last_child()
                .and_downcast::<gtk::Button>()
                .unwrap()
                .emit_clicked()
        };
        let capture = async |name: &str| {
            if let Ok(path) = std::env::var("ARCH_SSH_DIALOG_CAPTURE") {
                let w = active();
                let paint = gtk::WidgetPaintable::new(Some(&w));
                glib::timeout_future(Duration::from_millis(250)).await;
                let snap = gtk::Snapshot::new();
                paint.snapshot(&snap, w.width() as f64, w.height() as f64);
                let node = snap.to_node().unwrap();
                m.window
                    .renderer()
                    .unwrap()
                    .render_texture(&node, None)
                    .save_to_png(format!("{path}-{name}.png"))
                    .unwrap();
            }
        };
        let palette = gtk::CssProvider::new();
        gtk::style_context_add_provider_for_display(
            &gtk::prelude::WidgetExt::display(&m.window),
            &palette,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );
        for dark in [true, false] {
            apply_palette(&palette, dark);
            m.confirm(
                "Disconnect 1 active SSH session?",
                Confirmation::ClosePane,
                |_| panic!("cancelled"),
            );
            let w = active();
            m.confirm("Duplicate", Confirmation::Exit, |_| panic!("duplicate"));
            assert_eq!(active(), w);
            assert!(w.has_css_class("ssh-dialog"));
            assert_eq!(w.parent().as_ref(), Some(m.workspace.upcast_ref()));
            assert!(!m.content.can_focus() && !m.content.can_target());
            assert_eq!(
                gtk::prelude::GtkWindowExt::focus(&m.window),
                footer(&w).first_child()
            );
            capture(if dark { "dark" } else { "light" }).await;
            footer(&w)
                .first_child()
                .and_downcast::<gtk::Button>()
                .unwrap()
                .emit_clicked();
            assert!(!m.dialog_active.get());
            assert_eq!(gtk::prelude::GtkWindowExt::focus(&m.window), origin);
        }
        apply_palette(&palette, true);
        for kind in [
            Confirmation::ClosePane,
            Confirmation::CloseTab,
            Confirmation::Exit,
            Confirmation::DeleteHost,
            Confirmation::RemoveReference,
            Confirmation::ReplaceCredential,
            Confirmation::Discard,
            Confirmation::Import,
        ] {
            let calls = Rc::new(Cell::new(0));
            let count = calls.clone();
            m.confirm("Verify <literal> & details", kind, move |_| {
                count.set(count.get() + 1)
            });
            let w = active();
            assert_eq!(dialog::test_title(&w), kind.labels().0);
            accept(&w);
            assert_eq!(calls.get(), 1);
            assert!(!m.dialog_active.get());
        }
        m.confirm(
            "Replace matching hosts and their saved credentials?",
            Confirmation::Import,
            |m| {
                m.secrets(
                    "Verify SSH backup",
                    &["Original backup password"],
                    "Preview",
                    |_, _| panic!("cancelled"),
                );
            },
        );
        capture("restore").await;
        accept(&active());
        assert_eq!(dialog::test_title(&active()), "Verify SSH backup");
        capture("password").await;
        footer(&active())
            .first_child()
            .and_downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        for save in [false, true] {
            m.choose_file("Encrypted SSH backup", save, |_, _| panic!("cancelled"));
            capture(if save { "export" } else { "import" }).await;
            footer(&active())
                .first_child()
                .and_downcast::<gtk::Button>()
                .unwrap()
                .emit_clicked();
        }
        let submitted = Rc::new(Cell::new(false));
        let submitted_once = submitted.clone();
        m.secrets(
            "Change master password",
            &["Current password", "New password", "Confirm new password"],
            "Change password",
            move |_, values| {
                assert_eq!(values.len(), 3);
                submitted_once.set(true);
            },
        );
        accept(&active());
        assert!(submitted.get());
        m.secrets("Unlock SSH key", &["Key passphrase"], "Connect", |_, _| {
            panic!("locked")
        });
        m.show_lock();
        assert!(m.prompt.borrow().is_none());
        assert!(!m.dialog_active.get());
        m.confirm("Locked", Confirmation::DeleteHost, |_| panic!("locked"));
        assert!(!m.dialog_active.get());
        m.confirm(
            "Disconnect 1 active SSH session?",
            Confirmation::Exit,
            |_| panic!("cancelled"),
        );
        footer(&active())
            .first_child()
            .and_downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        m.window.destroy();
    });
}

#[cfg(test)]
#[test]
#[ignore = "requires a GTK display and an empty isolated SSH Manager test home"]
fn vault_idle_lifecycle() {
    use crate::workflows::ssh::Store;
    use std::time::Duration;
    assert_eq!(
        std::env::var("HOME").unwrap(),
        std::env::var("ARCH_SSH_GUI_FIXTURE").unwrap()
    );
    assert!(!Store::load().unwrap().1.has_vault());
    async fn settle(m: &Manager) {
        for _ in 0..2000 {
            glib::timeout_future(Duration::from_millis(20)).await;
            if !m.is_busy() {
                return;
            }
        }
        panic!("worker did not finish");
    }
    gtk::init().unwrap();
    let app = gtk::Application::new(None::<&str>, gio::ApplicationFlags::NON_UNIQUE);
    app.register(gio::Cancellable::NONE).unwrap();
    glib::MainContext::default().block_on(async {
        let m = Manager::new(&app, Route::Settings);
        m.present(false);
        settle(&m).await;
        m.unlock_screen.password.set_text("fixture-master");
        m.unlock_screen.confirmation.set_text("fixture-master");
        m.submit_unlock();
        settle(&m).await;
        assert!(m.unlocked.get());
        for seconds in [60, 300, 0, 900] {
            m.select_timeout(seconds);
            settle(&m).await;
            assert_eq!(Store::load().unwrap().1.settings.auto_lock_seconds, seconds);
            assert_eq!(
                m.preferences.borrow().as_ref().unwrap().auto_lock_seconds,
                seconds
            );
        }
        m.select_timeout(60);
        m.select_timeout(0);
        m.select_timeout(1);
        settle(&m).await;
        assert_eq!(Store::load().unwrap().1.settings.auto_lock_seconds, 1);
        for _ in 0..4 {
            glib::timeout_future(Duration::from_millis(350)).await;
            m.activity.borrow().record();
            assert!(m.unlocked.get());
        }
        gio::prelude::ActionGroupExt::activate_action(&m.window, "vault-expired", None);
        assert!(m.unlocked.get());
        for _ in 0..100 {
            glib::timeout_future(Duration::from_millis(25)).await;
            if !m.unlocked.get() {
                break;
            }
        }
        assert!(!m.unlocked.get());
        settle(&m).await;
        m.window.close();
    });
}
