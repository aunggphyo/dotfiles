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
    collections::{BTreeMap, BTreeSet},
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
    status: gtk::Label,
    content: gtk::Box,
    pub(super) unlock_screen: unlock::Unlock,
    auth_ready: Cell<bool>,
    lock_pending: Cell<bool>,
    alert: RefCell<Option<gio::Cancellable>>,
    prompt_window: RefCell<Option<gtk::Window>>,
    nav: BTreeMap<&'static str, gtk::ToggleButton>,
    monitors: RefCell<Vec<gio::FileMonitor>>,
    watched: RefCell<Vec<(PathBuf, bool)>>,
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
            .default_width(900)
            .default_height(560)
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

        let header = gtk::HeaderBar::new();
        window.set_titlebar(Some(&header));
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        content.set_vexpand(true);
        root.append(&content);
        let status = muted("");
        status.add_css_class("ssh-error");
        status.set_visible(false);
        root.append(&status);
        let unlock_screen = unlock::Unlock::new();
        window.set_child(Some(&unlock_screen.root));

        let sidebar = gtk::Box::new(gtk::Orientation::Vertical, 6);
        sidebar.add_css_class("ssh-sidebar");
        content.append(&sidebar);
        let stack = gtk::Stack::builder()
            .hexpand(true)
            .vexpand(true)
            .hhomogeneous(false)
            .vhomogeneous(false)
            .build();
        content.append(&stack);
        let sessions = sessions::Sessions::new();
        let hosts = hosts::Hosts::new();
        stack.add_named(&hosts.root, Some("hosts"));
        stack.add_named(&sessions.root, Some("sessions"));
        let settings_page = padded();
        stack.add_named(&scrolled(&settings_page), Some("settings"));
        let keys_page = padded();
        stack.add_named(&scrolled(&keys_page), Some("keys"));

        let mut nav: BTreeMap<&str, gtk::ToggleButton> = BTreeMap::new();
        for (name, title, glyph) in [
            ("hosts", "Hosts", "server"),
            ("sessions", "Sessions", "terminal"),
            ("keys", "SSH Keys", "key-round"),
            ("settings", "Settings", "settings"),
        ] {
            let button = gtk::ToggleButton::builder()
                .child(&outline(glyph, 20))
                .tooltip_text(title)
                .build();
            if name == "sessions" {
                let overlay = gtk::Overlay::new();
                overlay.set_child(Some(&outline(glyph, 20)));
                overlay.add_overlay(&sessions.badge);
                button.set_child(Some(&overlay));
            }
            button.update_property(&[gtk::accessible::Property::Label(title)]);
            button.add_css_class("flat");
            button.add_css_class("ssh-nav");
            if let Some(group) = nav.get("hosts") {
                button.set_group(Some(group));
            }
            sidebar.append(&button);
            nav.insert(name, button);
        }
        let spacer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        spacer.set_vexpand(true);
        sidebar.append(&spacer);
        let lock = gtk::Button::builder()
            .child(&outline("lock-keyhole", 20))
            .tooltip_text("Lock vault")
            .build();
        lock.update_property(&[gtk::accessible::Property::Label("Lock vault")]);
        lock.add_css_class("flat");
        lock.add_css_class("ssh-lock-button");
        sidebar.append(&lock);

        let this = Rc::new(Self {
            window,
            stack,
            hosts,
            sessions,
            settings_page,
            keys_page,
            status,
            content: root,
            unlock_screen,
            auth_ready: Cell::new(false),
            lock_pending: Cell::new(false),
            alert: Default::default(),
            prompt_window: Default::default(),
            nav,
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
        let weak = Rc::downgrade(&this);
        lock.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                this.lock();
            }
        });
        this.refresh();
        this
    }

    fn bind(self: &Rc<Self>) {
        for (name, button) in &self.nav {
            let route = match *name {
                "sessions" => Route::Sessions,
                "keys" => Route::Keys,
                "settings" => Route::Settings,
                _ => Route::Hosts,
            };
            button.connect_clicked({
                let weak = Rc::downgrade(self);
                move |_| {
                    if let Some(this) = weak.upgrade() {
                        this.nav[this
                            .stack
                            .visible_child_name()
                            .as_deref()
                            .unwrap_or("hosts")]
                        .set_active(true);
                        this.navigate(route.clone());
                    }
                }
            });
        }
        self.window.connect_close_request({
            let weak = Rc::downgrade(self);
            move |_| {
                let Some(this) = weak.upgrade() else {
                    return glib::Propagation::Proceed;
                };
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
                if weak.upgrade().is_some_and(|m| m.sessions.root.is_mapped()) {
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
                if weak.upgrade().is_some_and(|m| m.sessions.root.is_mapped()) {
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
                    m.discard(|m| {
                        m.page("sessions");
                        m.sessions.new_session();
                    });
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            })),
        ));
        self.window.add_controller(shortcuts);

        let action = gio::SimpleAction::new("vault-expired", None);
        let weak = Rc::downgrade(self);
        action.connect_activate(move |_, _| {
            if let Some(this) = weak.upgrade() {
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
        self.nav[name].set_active(true);
    }

    fn has_draft(&self) -> bool {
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
        self.confirm("Discard unsaved host changes?", "Discard", move |this| {
            this.form.take();
            this.show_selected(false);
            after(this);
        });
    }

    fn route(self: &Rc<Self>, route: Route) {
        self.message("");
        match route {
            Route::Hosts => self.page("hosts"),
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
        self.run_operation(
            Box::new(move |backend| backend.manage(request).map_err(Into::into)),
            Box::new(after),
        );
    }

    pub fn operation(
        self: &Rc<Self>,
        job: impl FnOnce(&mut Backend) -> Output<Event> + Send + 'static,
        after: impl FnOnce(&Rc<Self>, Output<()>) + 'static,
    ) {
        if !self.unlocked.get() {
            return;
        }
        self.run_operation(
            Box::new(move |backend| {
                backend.refresh()?;
                backend.require_unlocked()?;
                job(backend)
            }),
            Box::new(after),
        );
    }

    fn run_operation(self: &Rc<Self>, job: Job, after: Reply) {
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
            let result = work.and_then(|(event, authenticated, key_refs, terminals)| {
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
                Err(Problem::Error(message)) => this.message(message),
                _ => {}
            }
            after(&this, result);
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
        if self.sessions.root.is_mapped() && self.pending.borrow().is_none() {
            self.pending.replace(Some(Route::Sessions));
        }
        self.sessions.lock();
        self.window.set_child(Some(&self.unlock_screen.root));
        if let Some(alert) = self.alert.take() {
            alert.cancel();
        }
        if let Some(prompt) = self.prompt_window.take() {
            prompt.destroy();
        }
        self.dialog_active.set(false);
        self.clear_editor();
        self.entries.take();
        self.selected.take();
        self.hosts.search.set_text("");
        self.hosts.sync(self);
        self.key_files.take();
        self.key_refs.take();
        self.preferences.take();
        self.terminals.take();
        clear(&self.keys_page);
        clear(&self.settings_page);
        self.status.set_label("");
        self.status.set_visible(false);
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
        let Some(settings) = settings.filter(|_| unlocked) else {
            self.show_lock();
            self.unlock_screen.setup(!vault_exists);
            self.unlock_screen.set_ready(true);
            return;
        };

        let opening = !self.unlocked.replace(true);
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
            self.window.set_child(Some(&self.content));
            self.page("hosts");
        }
        if opening || hosts_changed {
            let entries = self.entries.borrow();
            self.sessions.picker.sync(&entries);
            if self
                .selected
                .borrow()
                .as_ref()
                .is_none_or(|name| !entries.iter().any(|host| &host.name == name))
            {
                self.selected
                    .replace(entries.first().map(|host| host.name.clone()));
            }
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

    pub fn message(&self, text: &str) {
        if !self.unlocked.get() {
            self.unlock_screen.message(text);
            return;
        }
        self.status.set_label(text);
        self.status.set_visible(!text.is_empty());
    }

    pub fn confirm(
        self: &Rc<Self>,
        title: &str,
        accept: &str,
        after: impl FnOnce(&Rc<Self>) + 'static,
    ) {
        if !self.unlocked.get() || self.dialog_active.replace(true) {
            return;
        }
        let dialog = gtk::AlertDialog::builder()
            .message(title)
            .modal(true)
            .buttons(vec!["Cancel", accept])
            .default_button(0)
            .cancel_button(0)
            .build();
        let weak = Rc::downgrade(self);
        let cancel = gio::Cancellable::new();
        self.alert.replace(Some(cancel.clone()));
        dialog.choose(Some(&self.window), Some(&cancel), move |response| {
            if let Some(this) = weak.upgrade() {
                this.alert.take();
                this.dialog_active.set(false);
                if this.unlocked.get() && matches!(response, Ok(1)) {
                    after(&this);
                }
                this.handle_pending();
            }
        });
    }

    pub fn prompt(
        self: &Rc<Self>,
        title: &str,
        body: &gtk::Box,
        submit: &str,
        after: impl FnOnce(&Rc<Self>) + 'static,
    ) {
        if !self.unlocked.get() || self.dialog_active.replace(true) {
            return;
        }
        let dialog = gtk::Window::builder()
            .transient_for(&self.window)
            .destroy_with_parent(true)
            .modal(true)
            .title(title)
            .default_width(330)
            .build();
        dialog.add_css_class("ssh-manager");
        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        footer.set_halign(gtk::Align::End);
        let cancel = button("Cancel");
        let accept = button(submit);
        accept.add_css_class("suggested-action");
        footer.append(&cancel);
        footer.append(&accept);
        body.append(&footer);
        dialog.set_child(Some(body));
        let weak = Rc::downgrade(self);
        dialog.connect_close_request(move |_| {
            if let Some(this) = weak.upgrade() {
                this.prompt_window.take();
                this.dialog_active.set(false);
                this.handle_pending();
            }
            glib::Propagation::Proceed
        });
        cancel.connect_clicked({
            let dialog = dialog.downgrade();
            move |_| {
                if let Some(dialog) = dialog.upgrade() {
                    dialog.close();
                }
            }
        });
        let after = RefCell::new(Some(after));
        let weak = Rc::downgrade(self);
        let weak_dialog = dialog.downgrade();
        accept.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade()
                && this.unlocked.get()
                && let Some(after) = after.take()
            {
                after(&this);
            }
            if let Some(dialog) = weak_dialog.upgrade() {
                dialog.close();
            }
        });
        let escape = gtk::ShortcutController::new();
        escape.set_scope(gtk::ShortcutScope::Managed);
        let weak = dialog.downgrade();
        escape.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("Escape"),
            Some(gtk::CallbackAction::new(move |_, _| {
                if let Some(dialog) = weak.upgrade() {
                    dialog.close();
                }
                glib::Propagation::Stop
            })),
        ));
        dialog.add_controller(escape);
        self.prompt_window.replace(Some(dialog.clone()));
        dialog.present();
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
        self.prompt(title, &body, submit, move |this| {
            let values = inputs
                .iter()
                .map(|input| SecretText::new(&input.text()))
                .collect();
            for input in &inputs {
                input.set_text("");
            }
            after(this, values);
        });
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

    #[allow(deprecated)]
    pub fn choose_file(
        self: &Rc<Self>,
        title: &str,
        save: bool,
        after: impl FnOnce(&Rc<Self>, PathBuf) + 'static,
    ) {
        // A local GTK chooser works with process dump protection. The desktop
        // portal cannot inspect a non-dumpable process under /proc.
        let chooser = gtk::FileChooserWidget::new(if save {
            gtk::FileChooserAction::Save
        } else {
            gtk::FileChooserAction::Open
        });
        chooser.set_size_request(550, 360);
        if let Ok(home) = crate::common::home() {
            let _ = chooser.set_current_folder(Some(&gio::File::for_path(home)));
        }
        if save {
            chooser.set_current_name("arch-ssh-backup.json");
        }
        let body = padded();
        body.append(&chooser);
        self.prompt(
            title,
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
            Err(error) => {
                self.connecting.set(false);
                self.message(&error.to_string());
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
                .prepare_connect(&connect_name, None, passphrase)?;
            let mut writer = writer;
            connection
                .launch_independent(Box::new(move |locked| {
                    use std::io::Write;
                    let _ = writer.write_all(&[if locked { 2 } else { 1 }]);
                }))
                .map_err(Problem::from)
        });
        glib::spawn_future_local(async move {
            let launched = input
                .read_bytes_future(1, glib::Priority::DEFAULT)
                .await
                .ok()
                .and_then(|bytes| bytes.as_ref().first().copied());
            if let Some(status) = launched {
                this.connecting.set(false);
                if !this.closed.get() && status == 2 && this.view_generation.get() == generation {
                    this.lock();
                }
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
                Err(Problem::Error(message)) => this.message(&message),
                Ok(()) => this.refresh(),
            }
        });
    }
}

pub(super) fn apply_palette(provider: &gtk::CssProvider, dark: bool) {
    let fallback = if dark {
        [
            "#1c1c1e", "#d1d1d6", "#98989d", "#38383a", "#252527", "#f0f0f2", "#e49ca9", "#38383a",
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
    let load = |colors: [&str; ROLES.len()], provider: &gtk::CssProvider| {
        let mut css = String::new();
        for (role, color) in ROLES.into_iter().zip(colors) {
            css.push_str(&format!("@define-color ssh_{role} {color};\n"));
        }
        css.push_str(include_str!("style.css"));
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
