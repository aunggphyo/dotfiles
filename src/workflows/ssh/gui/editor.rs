use super::{window::Manager, *};
use crate::workflows::ssh::{
    Auth,
    ui::{HostItem, Request, SecretText, SettingsPayload, parse_port},
    valid_hostname, valid_username,
};

const DEFAULT_AUTH: u32 = 0;
const IDENTITY_FILE: u32 = 1;
const PASSWORD: u32 = 2;
const VAULT_KEY: u32 = 3;

#[derive(Clone, PartialEq)]
struct Fields {
    name: String,
    hostname: String,
    user: String,
    port: String,
    auth: u32,
    identity: String,
}

#[derive(Clone)]
pub(super) struct Editor {
    original: Option<HostItem>,
    duplicate: bool,
    initial: Fields,
    name: gtk::Entry,
    host: gtk::Entry,
    user: gtk::Entry,
    port: gtk::Entry,
    auth: gtk::SingleSelection,
    identity: gtk::Entry,
    password: gtk::PasswordEntry,
    passphrase: gtk::PasswordEntry,
    key_fields: gtk::Box,
    password_field: gtk::Box,
    passphrase_field: gtk::Box,
    hint: gtk::Label,
    save: gtk::Button,
    cancel: gtk::Button,
    root: gtk::Box,
}

impl Editor {
    pub(super) fn editing(&self, name: &str) -> bool {
        !self.duplicate && self.original.as_ref().is_some_and(|h| h.name == name)
    }

    fn fields(&self) -> Fields {
        Fields {
            name: self.name.text().trim().into(),
            hostname: self.host.text().trim().into(),
            user: self.user.text().trim().into(),
            port: self.port.text().trim().into(),
            auth: self.auth.selected(),
            identity: self.identity.text().trim().into(),
        }
    }

    fn keeps_password(&self) -> bool {
        self.original
            .as_ref()
            .is_some_and(|original| original.has_credential && original.auth == Auth::Password)
    }

    fn keeps_key(&self) -> bool {
        self.original
            .as_ref()
            .is_some_and(|original| original.has_credential && original.auth == Auth::Key)
    }

    pub fn dirty(&self) -> bool {
        self.fields() != self.initial
            || self.duplicate
            || !self.password.text().is_empty()
            || !self.passphrase.text().is_empty()
    }

    fn validate(&self, entries: &[HostItem]) -> std::result::Result<Fields, &'static str> {
        let fields = self.fields();
        if fields.name.is_empty() {
            return Err("Enter a display name.");
        }
        if fields.name.chars().any(char::is_control)
            || entries.iter().any(|host| {
                host.name == fields.name
                    && (self.duplicate
                        || self
                            .original
                            .as_ref()
                            .is_none_or(|original| original.name != fields.name))
            })
        {
            return Err("Choose a unique display name.");
        }
        if !valid_hostname(&fields.hostname) {
            return Err("Enter a valid hostname or IP address.");
        }
        if !fields.user.is_empty() && !valid_username(&fields.user) {
            return Err("Enter a valid SSH username.");
        }
        if parse_port(&fields.port, false).is_err() {
            return Err("Use a port between 1 and 65535.");
        }
        if fields.auth == PASSWORD {
            if fields.user.is_empty() {
                return Err("Password authentication needs a username.");
            }
            if !self.keeps_password() && self.password.text().is_empty() {
                return Err("Enter an SSH password.");
            }
        }
        if (fields.auth == IDENTITY_FILE || (fields.auth == VAULT_KEY && !self.keeps_key()))
            && fields.identity.is_empty()
        {
            return Err("Choose a private SSH identity file.");
        }
        if fields.auth == VAULT_KEY
            && fields.identity.is_empty()
            && !self.passphrase.text().is_empty()
        {
            return Err("Choose the key file to replace the stored passphrase.");
        }
        Ok(fields)
    }

    fn update(&self, entries: &[HostItem]) {
        let auth = self.auth.selected();
        self.key_fields
            .set_visible(matches!(auth, IDENTITY_FILE | VAULT_KEY));
        self.password_field.set_visible(auth == PASSWORD);
        self.passphrase_field.set_visible(auth == VAULT_KEY);
        let validation = self.validate(entries);
        self.cancel.set_visible(self.dirty());
        self.save.set_sensitive(self.dirty() && validation.is_ok());
        let mut hint = "";
        if self.dirty()
            && let Err(message) = validation
        {
            hint = message;
        }
        self.hint.set_label(hint);
        self.hint.set_visible(!hint.is_empty());
    }

    fn new(
        manager: &Rc<Manager>,
        original: Option<HostItem>,
        duplicate: bool,
        preferences: &SettingsPayload,
    ) -> Self {
        let name = gtk::Entry::new();
        let host = gtk::Entry::new();
        let user = gtk::Entry::new();
        let port = gtk::Entry::builder()
            .input_purpose(gtk::InputPurpose::Digits)
            .max_length(5)
            .placeholder_text("Default")
            .build();
        let (auth_button, auth) = select::control(
            &[
                "SSH agent / config",
                "SSH identity file",
                "Password",
                "SSH key in vault",
            ],
            &["terminal", "file-key", "lock-keyhole", "key-round"],
        );
        let identity = gtk::Entry::builder()
            .placeholder_text("Private key path")
            .build();
        let password = gtk::PasswordEntry::builder().show_peek_icon(true).build();
        let passphrase = gtk::PasswordEntry::builder().show_peek_icon(true).build();
        for input in [&name, &host, &user, &identity] {
            input.set_width_chars(12);
            input.set_max_width_chars(30);
        }
        port.set_width_chars(7);
        port.set_max_width_chars(14);
        let initial = if let Some(item) = &original {
            Fields {
                name: if duplicate {
                    format!("{} copy", item.name)
                } else {
                    item.name.clone()
                },
                hostname: if item.hostname.is_empty() {
                    item.alias.clone()
                } else {
                    item.hostname.clone()
                },
                user: item.user.clone(),
                port: item.port.map_or_else(String::new, |port| port.to_string()),
                auth: if item.auth == Auth::Password {
                    PASSWORD
                } else if item.has_credential {
                    VAULT_KEY
                } else if !item.identity_file.is_empty() {
                    IDENTITY_FILE
                } else {
                    DEFAULT_AUTH
                },
                identity: item.identity_file.clone(),
            }
        } else {
            Fields {
                name: String::new(),
                hostname: String::new(),
                user: preferences.default_username.clone(),
                port: preferences.default_port.to_string(),
                auth: DEFAULT_AUTH,
                identity: String::new(),
            }
        };
        name.set_text(&initial.name);
        host.set_text(&initial.hostname);
        user.set_text(&initial.user);
        port.set_text(&initial.port);
        auth.set_selected(initial.auth);
        identity.set_text(&initial.identity);
        if original.as_ref().is_some_and(|item| item.has_credential) {
            password.set_tooltip_text(Some("Leave blank to keep the encrypted password"));
            passphrase.set_tooltip_text(Some("Only used when importing a replacement key"));
        }

        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let header = segments::bar();
        let existing = original.as_ref().filter(|_| !duplicate);
        let heading = if duplicate {
            "Duplicate host"
        } else {
            existing.map_or("New host", |host| host.name.as_str())
        };
        let title = ellipsized(heading);
        title.add_css_class("ssh-page-title");
        title.set_hexpand(true);
        title.set_max_width_chars(1);
        title.set_tooltip_text(Some(heading));
        header.append(&title);
        if let Some(host) = existing {
            segments::trailing(&header, &hosts::Hosts::actions(manager, &host.name));
        }
        let close = icon_button("x", "Close inspector");
        let weak = Rc::downgrade(manager);
        close.connect_clicked(move |_| {
            if let Some(m) = weak.upgrade() {
                m.discard(|m| {
                    m.close_inspector();
                    m.hosts.search.grab_focus();
                });
            }
        });
        segments::trailing(&header, &close);
        root.append(&header);
        root.append(&section_separator());

        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let connection = section("General");
        connection.append(&field("Display name", &name));
        connection.append(&field("Hostname or IP address", &host));
        connection.append(&layout::field_pair(
            &field("Username", &user),
            &field("Port", &port),
        ));
        body.append(&connection);
        body.append(&section_separator());

        let authentication = section("Authentication");
        auth_button.update_property(&[gtk::accessible::Property::Label("Authentication")]);
        authentication.append(&auth_button);
        let identity_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        identity_row.add_css_class("ssh-identity-select");
        identity.update_property(&[gtk::accessible::Property::Label("SSH identity file")]);
        identity.set_hexpand(true);
        identity_row.append(&identity);
        let browse = icon_button("folder-open", "Choose identity file");
        segments::trailing(&identity_row, &browse);

        {
            let weak = Rc::downgrade(manager);
            let entry = identity.downgrade();
            browse.connect_clicked(move |_| {
                if let Some(manager) = weak.upgrade() {
                    let entry = entry.clone();
                    manager.choose_file(
                        "Choose a private SSH identity file",
                        false,
                        move |_, path| {
                            if let (Some(entry), Some(path)) = (entry.upgrade(), path.to_str()) {
                                entry.set_text(path);
                            }
                        },
                    );
                }
            });
        }
        let available_keys = manager.key_files.borrow();
        if !available_keys.is_empty() {
            select::identities(&identity_row, &identity, &available_keys);
        }
        let key_fields = field("SSH identity file", &identity_row);
        authentication.append(&key_fields);
        let password_field = field("SSH password", &password);
        let passphrase_field = field("Key passphrase (optional)", &passphrase);
        authentication.append(&password_field);
        authentication.append(&passphrase_field);
        let hint = muted("");
        authentication.append(&hint);
        body.append(&authentication);
        root.append(&scrolled(&body));
        root.append(&section_separator());

        let footer = segments::footer();
        footer.add_css_class("ssh-editor-footer");
        let cancel = button("Cancel");
        cancel.add_css_class("flat");
        cancel.connect_clicked({
            let weak = Rc::downgrade(manager);
            move |_| {
                if let Some(manager) = weak.upgrade() {
                    manager.show_selected(false);
                }
            }
        });
        segments::leading(&footer, &cancel);
        let save = gtk::Button::with_label("Save changes");
        if existing.is_none() {
            save.add_css_class("suggested-action");
        }
        save.connect_clicked({
            let weak = Rc::downgrade(manager);
            move |_| {
                if let Some(manager) = weak.upgrade() {
                    manager.submit_editor();
                }
            }
        });
        save.set_hexpand(true);
        segments::append(&footer, &save);
        if let Some(host) = existing {
            let connect = button("Connect");
            connect.add_css_class("suggested-action");
            let weak = Rc::downgrade(manager);
            let name = host.name.clone();
            connect.connect_clicked(move |_| {
                if let Some(m) = weak.upgrade() {
                    m.connect_host(name.clone())
                }
            });
            connect.set_hexpand(true);
            segments::trailing(&footer, &connect);
        }
        root.append(&footer);
        let shortcuts = gtk::ShortcutController::new();
        let weak = Rc::downgrade(manager);
        let submit = gtk::CallbackAction::new(move |_, _| {
            if let Some(manager) = weak.upgrade() {
                manager.submit_editor();
            }
            glib::Propagation::Stop
        });
        shortcuts.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("<Control>Return"),
            Some(submit),
        ));
        root.add_controller(shortcuts);

        let this = Self {
            original,
            duplicate,
            initial,
            name,
            host,
            user,
            port,
            auth,
            identity,
            password,
            passphrase,
            key_fields,
            password_field,
            passphrase_field,
            hint,
            save,
            cancel,
            root,
        };
        let changed = {
            let weak = Rc::downgrade(manager);
            move || {
                if let Some(manager) = weak.upgrade()
                    && let Some(editor) = manager.form.borrow().as_ref()
                {
                    editor.update(&manager.entries.borrow());
                }
            }
        };
        for entry in [
            &this.name,
            &this.host,
            &this.user,
            &this.port,
            &this.identity,
        ] {
            let changed = changed.clone();
            entry.connect_changed(move |_| changed());
        }
        for entry in [&this.password, &this.passphrase] {
            let changed = changed.clone();
            entry.connect_changed(move |_| changed());
        }
        this.auth.connect_selected_notify(move |_| changed());
        this
    }
}

impl Manager {
    pub fn show_selected(self: &Rc<Self>, focus: bool) {
        let name = self.selected.borrow().clone();
        let host = name.and_then(|name| {
            self.entries
                .borrow()
                .iter()
                .find(|host| host.name == name)
                .cloned()
        });
        if let Some(host) = host {
            self.open_editor(Some(host), false, focus);
        } else {
            self.close_inspector();
        }
    }

    pub(super) fn close_inspector(&self) {
        self.selected.take();
        self.hosts.select(None);
        self.hosts.show_details(false);
        self.clear_editor();
    }

    pub(super) fn clear_editor(&self) {
        if let Some(editor) = self.form.take() {
            editor.password.set_text("");
            editor.passphrase.set_text("");
        }
        clear(&self.hosts.details);
    }

    pub fn open_editor(self: &Rc<Self>, host: Option<HostItem>, duplicate: bool, focus: bool) {
        if !self.unlocked.get() {
            return;
        }
        let Some(settings) = self.preferences.borrow().clone() else {
            return;
        };
        self.clear_editor();
        let editor = Editor::new(self, host, duplicate, &settings);
        self.hosts.details.append(&editor.root);
        editor.update(&self.entries.borrow());
        self.hosts.show_details(true);
        if focus {
            editor.name.grab_focus();
        }
        self.form.replace(Some(editor));
    }

    fn submit_editor(self: &Rc<Self>) {
        let Some(editor) = self.form.borrow().clone() else {
            return;
        };
        if !editor.dirty() || editor.validate(&self.entries.borrow()).is_err() {
            return;
        }
        let auth = editor.auth.selected();
        let removing_credential = editor
            .original
            .as_ref()
            .is_some_and(|item| item.has_credential)
            && !editor.duplicate
            && ((editor.keeps_password()
                && (auth != PASSWORD || !editor.password.text().is_empty()))
                || (editor.keeps_key()
                    && (auth != VAULT_KEY || !editor.identity.text().is_empty())));
        if removing_credential {
            self.confirm(
                "Replace the stored SSH credential?",
                Confirmation::ReplaceCredential,
                |this| this.save_editor(),
            );
        } else {
            self.save_editor();
        }
    }

    fn save_editor(self: &Rc<Self>) {
        if self.is_busy() {
            return;
        }
        let Some(editor) = self.form.borrow().clone() else {
            return;
        };
        let Ok(fields) = editor.validate(&self.entries.borrow()) else {
            return;
        };
        if let Some(original) = &editor.original
            && !self.entries.borrow().contains(original)
        {
            self.message("This host changed in another window. Reopen it before saving.");
            return;
        }
        let auth = if fields.auth == PASSWORD {
            Auth::Password
        } else {
            Auth::Key
        };
        let password = if fields.auth == PASSWORD {
            SecretText::new(&editor.password.text())
        } else {
            SecretText::default()
        };
        let passphrase = if fields.auth == VAULT_KEY {
            SecretText::new(&editor.passphrase.text())
        } else {
            SecretText::default()
        };
        let replace_credential = match fields.auth {
            PASSWORD => !editor.password.text().is_empty(),
            VAULT_KEY => !fields.identity.is_empty(),
            _ => true,
        };
        let key_mode = match fields.auth {
            VAULT_KEY => "import",
            IDENTITY_FILE => "file",
            _ => "config",
        };
        let saved_name = fields.name.clone();
        let request = Request::SaveHost {
            source: editor.original.as_ref().map(|host| host.name.clone()),
            duplicate: editor.duplicate,
            name: fields.name,
            hostname: fields.hostname,
            port: fields.port,
            user: fields.user,
            auth,
            key_mode: key_mode.into(),
            key_path: fields.identity,
            passphrase,
            password,
            replace_credential,
        };
        editor.root.set_sensitive(false);
        self.manage(request, move |this, result| {
            editor.root.set_sensitive(true);
            match result {
                Ok(()) => {
                    this.hosts.reveal(this, &saved_name);
                    this.show_selected(false);
                }
                _ => {}
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{path::Path, time::Duration};

    async fn until(predicate: impl Fn() -> bool) {
        for _ in 0..1500 {
            if predicate() {
                return;
            }
            glib::timeout_future(Duration::from_millis(20)).await;
        }
        panic!("SSH Manager did not reach the expected state");
    }

    #[test]
    #[ignore = "requires a graphical GTK session and a temporary HOME with a fixture terminal"]
    fn gtk_management_actions_never_activate_terminal() {
        let fixture = std::env::var("ARCH_SSH_GUI_FIXTURE").expect("temporary fixture HOME");
        assert_eq!(std::env::var("HOME").as_deref(), Ok(fixture.as_str()));
        let fixture = Path::new(&fixture);
        let terminal_marker = fixture.join("terminal-args");
        assert!(fixture.join("tools/alacritty").is_file());

        gtk::init().unwrap();
        let app = gtk::Application::new(None::<&str>, gio::ApplicationFlags::NON_UNIQUE);
        app.register(gio::Cancellable::NONE).unwrap();
        glib::MainContext::default().block_on(async {
            let manager = Manager::new(&app, Route::Add);
            manager.present(false);
            until(|| !manager.is_busy()).await;
            assert_eq!(
                manager.workspace.child().unwrap(),
                manager.unlock_screen.root
            );
            assert!(manager.entries.borrow().is_empty());
            assert!(manager.preferences.borrow().is_none());
            manager.connect_host("Fixture host".into());
            assert_eq!(manager.sessions.created(), 0);
            manager.unlock_screen.password.set_text("fixture-master");
            manager
                .unlock_screen
                .confirmation
                .set_text("fixture-master");
            manager
                .unlock_screen
                .password
                .emit_by_name::<()>("activate", &[]);
            until(|| manager.form.borrow().is_some()).await;
            let editor = manager.form.borrow().clone().unwrap();
            assert!(!editor.save.is_sensitive());
            editor.name.set_text("Fixture host");
            editor.host.set_text("example.test");
            editor.user.set_text("test-user");
            editor.port.set_text("0");
            assert!(!editor.save.is_sensitive());
            editor.port.set_text("2222");
            editor.host.emit_activate();
            assert!(manager.entries.borrow().is_empty());
            assert!(!terminal_marker.exists());
            editor.save.emit_clicked();
            until(|| {
                !manager.is_busy()
                    && manager
                        .entries
                        .borrow()
                        .iter()
                        .any(|host| host.name == "Fixture host")
            })
            .await;

            manager.hosts.activate_menu_item("Fixture host", "Edit");
            let editor = manager.form.borrow().clone().unwrap();
            assert!(!editor.save.is_sensitive());
            editor.host.set_text("new.example.test");
            // Cancelling an inspector close must preserve the draft and selection.
            editor
                .root
                .first_child()
                .unwrap()
                .last_child()
                .and_downcast::<gtk::Button>()
                .unwrap()
                .emit_clicked();
            let prompt = manager.prompt.borrow().clone().unwrap();
            prompt
                .last_child()
                .unwrap()
                .first_child()
                .and_downcast::<gtk::Button>()
                .unwrap()
                .emit_clicked();
            until(|| !prompt.is_visible()).await;
            assert!(manager.hosts.details.is_visible());
            assert_eq!(manager.selected.borrow().as_deref(), Some("Fixture host"));
            assert_eq!(
                manager.form.borrow().as_ref().unwrap().host.text(),
                "new.example.test"
            );
            editor.save.emit_clicked();
            until(|| {
                !manager.is_busy() && manager.entries.borrow()[0].hostname == "new.example.test"
            })
            .await;

            manager
                .hosts
                .activate_menu_item("Fixture host", "Duplicate");
            let editor = manager.form.borrow().clone().unwrap();
            editor.save.emit_clicked();
            until(|| !manager.is_busy() && manager.entries.borrow().len() == 2).await;
            manager.navigate(Route::Settings);
            until(|| {
                !manager.is_busy()
                    && manager.stack.visible_child_name().as_deref() == Some("settings")
            })
            .await;
            manager.navigate(Route::Sessions);
            assert_eq!(manager.stack.visible_child_name().as_deref(), Some("hosts"));
            assert_eq!(manager.sessions.created(), 0);
            manager.navigate(Route::Keys);
            until(|| {
                !manager.is_busy() && manager.stack.visible_child_name().as_deref() == Some("keys")
            })
            .await;
            assert!(!terminal_marker.exists());

            manager.manage(
                Request::DeleteHost {
                    name: "Fixture host copy".into(),
                },
                |_, result| {
                    assert!(result.is_ok());
                },
            );
            until(|| !manager.is_busy() && manager.entries.borrow().len() == 1).await;
            assert!(!terminal_marker.exists());
            manager.lock();
            until(|| !manager.is_busy()).await;
            assert_eq!(
                manager.workspace.child().unwrap(),
                manager.unlock_screen.root
            );
            assert!(manager.entries.borrow().is_empty());
            assert!(manager.form.borrow().is_none());
            manager.unlock_screen.password.set_text("wrong-password");
            manager
                .unlock_screen
                .password
                .emit_by_name::<()>("activate", &[]);
            until(|| !manager.is_busy()).await;
            assert!(!manager.unlocked.get());
            assert!(!terminal_marker.exists());
            manager.unlock_screen.password.set_text("fixture-master");
            manager
                .unlock_screen
                .password
                .emit_by_name::<()>("activate", &[]);
            until(|| manager.unlocked.get()).await;
            assert_eq!(manager.entries.borrow().len(), 1);
            assert!(manager.selected.borrow().is_none());
            assert!(manager.form.borrow().is_none());
            assert!(!manager.hosts.details.is_visible());
            manager.manage(
                Request::SaveSettings {
                    default_port: "22".into(),
                    default_username: String::new(),
                    auto_lock_seconds: 1,
                    terminal: "alacritty".into(),
                    embedded: None,
                },
                |_, result| assert!(result.is_ok()),
            );
            until(|| !manager.is_busy()).await;
            manager.secrets("Fixture prompt", &["Fixture secret"], "Continue", |_, _| {});
            until(|| !manager.unlocked.get() && !manager.is_busy()).await;
            assert_eq!(
                manager.workspace.child().unwrap(),
                manager.unlock_screen.root
            );
            assert!(manager.prompt.borrow().is_none());
            manager.unlock_screen.password.set_text("fixture-master");
            manager
                .unlock_screen
                .password
                .emit_by_name::<()>("activate", &[]);
            until(|| manager.unlocked.get()).await;
            assert_eq!(manager.sessions.created(), 0);
            assert_eq!(manager.sessions.count(), 0);
            manager
                .hosts
                .activate_menu_item("Fixture host", "Open in External Terminal");
            until(|| terminal_marker.is_file()).await;
            let terminal_args = std::fs::read_to_string(&terminal_marker).unwrap();
            assert!(terminal_args.contains("-oStrictHostKeyChecking=yes"));
            assert!(terminal_args.contains("new.example.test"));
            assert!(manager.unlocked.get());
            assert!(
                manager
                    .worker
                    .lock()
                    .unwrap()
                    .as_ref()
                    .unwrap()
                    .require_unlocked()
                    .is_ok()
            );
            manager.window.close();
        });
    }
}
