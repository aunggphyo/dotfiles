use super::{window::Manager, *};
use crate::workflows::ssh::{
    ui::{Request, parse_port},
    valid_username,
    vault::{ConnectionMode, TerminalCursor, TerminalSettings},
};
use std::io::Write;

fn section(title: &str) -> gtk::Box {
    let content = padded();
    let heading = label(title);
    heading.add_css_class("ssh-section-title");
    content.append(&heading);
    content
}

fn row(title: &str, control: &impl IsA<gtk::Widget>) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.add_css_class("ssh-settings-row");
    let name = label(title);
    name.set_wrap(true);
    name.set_hexpand(true);
    name.set_mnemonic_widget(Some(control));
    if !control.as_ref().is::<gtk::Button>() {
        control
            .as_ref()
            .update_property(&[gtk::accessible::Property::Label(title)]);
    }
    row.append(&name);
    row.append(control);
    row
}

fn control_width(control: &impl IsA<gtk::Widget>) {
    control.set_size_request(210, -1);
    control.set_valign(gtk::Align::Center);
}

impl Manager {
    pub fn render_settings(self: &Rc<Self>) {
        let Some(prefs) = self.preferences.borrow().clone() else {
            return;
        };
        let installed = self.terminals.borrow().clone();
        clear(&self.settings_page);
        let save = button("Save settings");
        save.add_css_class("suggested-action");
        save.set_sensitive(false);
        let defaults = section("Connection Defaults");
        defaults.prepend(&toolbar("Settings", &[&save]));
        self.settings_page.append(&defaults);

        let user = gtk::Entry::builder()
            .text(&prefs.default_username)
            .width_chars(14)
            .build();
        let port = gtk::Entry::builder()
            .text(prefs.default_port.to_string())
            .width_chars(7)
            .input_purpose(gtk::InputPurpose::Digits)
            .max_length(5)
            .build();
        control_width(&user);
        control_width(&port);
        defaults.append(&row("Default username", &user));
        defaults.append(&row("Default port", &port));

        self.settings_page.append(&section_separator());
        let terminal_section = section("Terminal");
        self.settings_page.append(&terminal_section);
        let (mode_button, mode) = select::plain(&["In-app", "External"]);
        mode.set_selected(u32::from(prefs.embedded.mode == ConnectionMode::External));
        control_width(&mode_button);
        terminal_section.append(&row("Default connection mode", &mode_button));
        let (terminal_button, terminal) = select::plain(
            &std::iter::once("Automatic")
                .chain(installed.iter().map(|(_, label)| *label))
                .collect::<Vec<_>>(),
        );
        terminal.set_selected(
            installed
                .iter()
                .position(|(id, _)| *id == prefs.terminal)
                .map_or(0, |index| index as u32 + 1),
        );
        control_width(&terminal_button);
        terminal_section.append(&row("External terminal", &terminal_button));
        if installed.is_empty() {
            terminal_section.append(&muted("No supported terminal emulator found."));
        }

        let (font_button, font) = select::plain(
            &std::iter::once("Ghostty default".to_string())
                .chain((6..=36).map(|i| format!("{i} pt")))
                .collect::<Vec<_>>()
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
        );
        font.set_selected(
            prefs
                .embedded
                .font_size
                .map_or(0, |size| u32::from(size.saturating_sub(5))),
        );
        let scroll = gtk::SpinButton::with_range(100., 100000., 100.);
        scroll.set_value(f64::from(prefs.embedded.scrollback));
        let (cursor_button, cursor) = select::plain(&["Block", "Bar", "Underline"]);
        cursor.set_selected(match prefs.embedded.cursor {
            TerminalCursor::Block => 0,
            TerminalCursor::Ibeam => 1,
            TerminalCursor::Underline => 2,
        });
        let confirm = gtk::Switch::builder()
            .active(prefs.embedded.confirm_close)
            .valign(gtk::Align::Center)
            .build();
        let copy = gtk::Switch::builder()
            .active(prefs.embedded.copy_selection)
            .valign(gtk::Align::Center)
            .build();
        control_width(&font_button);
        control_width(&scroll);
        control_width(&cursor_button);
        terminal_section.append(&row("Font size", &font_button));
        terminal_section.append(&row("Scrollback lines", &scroll));
        terminal_section.append(&row("Cursor style", &cursor_button));
        terminal_section.append(&row("Confirm before closing active sessions", &confirm));
        terminal_section.append(&row("Copy on selection", &copy));
        let embedded = {
            let mode = mode.downgrade();
            let font = font.downgrade();
            let scroll = scroll.downgrade();
            let cursor = cursor.downgrade();
            let confirm = confirm.downgrade();
            let copy = copy.downgrade();
            move || {
                Some(TerminalSettings {
                    mode: if mode.upgrade()?.selected() == 0 {
                        ConnectionMode::Embedded
                    } else {
                        ConnectionMode::External
                    },
                    font_size: match font.upgrade()?.selected() {
                        0 => None,
                        i => Some((i + 5) as u16),
                    },
                    scrollback: scroll.upgrade()?.value_as_int() as u32,
                    cursor: match cursor.upgrade()?.selected() {
                        0 => TerminalCursor::Block,
                        1 => TerminalCursor::Ibeam,
                        _ => TerminalCursor::Underline,
                    },
                    confirm_close: confirm.upgrade()?.is_active(),
                    copy_selection: copy.upgrade()?.is_active(),
                })
            }
        };
        self.settings_page.append(&section_separator());
        let vault = section("Credential Vault");
        self.settings_page.append(&vault);
        let mut timeouts = vec![
            ("1 minute".into(), 60),
            ("5 minutes".into(), 300),
            ("15 minutes".into(), 900),
            ("On close".into(), 0),
        ];
        if !timeouts
            .iter()
            .any(|(_, seconds)| *seconds == prefs.auto_lock_seconds)
        {
            timeouts.push((
                format!("{} seconds", prefs.auto_lock_seconds),
                prefs.auto_lock_seconds,
            ));
        }
        let (timeout_button, timeout) = select::plain(
            &timeouts
                .iter()
                .map(|(title, _)| title.as_str())
                .collect::<Vec<_>>(),
        );
        timeout.set_selected(
            timeouts
                .iter()
                .position(|(_, seconds)| *seconds == prefs.auto_lock_seconds)
                .unwrap_or(0) as u32,
        );
        control_width(&timeout_button);
        vault.append(&row("Auto-lock", &timeout_button));

        let lock_on_connect = gtk::Switch::builder()
            .active(prefs.lock_on_connect)
            .valign(gtk::Align::Center)
            .build();
        vault.append(&row("Lock after connecting", &lock_on_connect));

        let rekey = button("Change password");
        control_width(&rekey);
        rekey.connect_clicked({
            let weak = Rc::downgrade(self);
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.secrets(
                        "Change master password",
                        &["Current password", "New password", "Confirm new password"],
                        "Change password",
                        |this, values| {
                            let mut values = values.into_iter();
                            this.manage(
                                Request::ChangeMaster {
                                    current: values.next().unwrap(),
                                    next: values.next().unwrap(),
                                    confirm: values.next().unwrap(),
                                },
                                |this, result| {
                                    if result.is_ok() {
                                        this.render_settings();
                                    }
                                },
                            );
                        },
                    );
                }
            }
        });
        let master = row("Master password", &rekey);
        vault.set_widget_name("ssh-vault-controls");
        vault.append(&master);

        let initial_terminal = terminal.selected();
        let changed = {
            let embedded = embedded.clone();
            let user = user.downgrade();
            let port = port.downgrade();
            let terminal = terminal.downgrade();
            let lock_on_connect = lock_on_connect.downgrade();
            let save = save.downgrade();
            move || {
                let (Some(user), Some(port), Some(terminal), Some(lock), Some(save)) = (
                    user.upgrade(),
                    port.upgrade(),
                    terminal.upgrade(),
                    lock_on_connect.upgrade(),
                    save.upgrade(),
                ) else {
                    return;
                };
                let user = user.text();
                let user = user.trim();
                let port = parse_port(&port.text(), true);
                save.set_sensitive(
                    (user.is_empty() || valid_username(user))
                        && port.is_ok()
                        && (user != prefs.default_username
                            || port.ok().flatten() != Some(prefs.default_port)
                            || embedded().as_ref() != Some(&prefs.embedded)
                            || terminal.selected() != initial_terminal
                            || lock.is_active() != prefs.lock_on_connect),
                );
            }
        };
        user.connect_changed({
            let changed = changed.clone();
            move |_| changed()
        });
        port.connect_changed({
            let changed = changed.clone();
            move |_| changed()
        });
        terminal.connect_selected_notify({
            let changed = changed.clone();
            move |_| changed()
        });
        timeout.connect_selected_notify({
            let weak = Rc::downgrade(self);
            let options = timeouts.clone();
            move |model| {
                if let Some(this) = weak.upgrade()
                    && let Some((_, seconds)) = options.get(model.selected() as usize)
                {
                    this.select_timeout(*seconds);
                }
            }
        });
        for dropdown in [&mode, &font, &cursor] {
            let changed = changed.clone();
            dropdown.connect_selected_notify(move |_| changed());
        }
        for switch in [&confirm, &copy] {
            let changed = changed.clone();
            switch.connect_active_notify(move |_| changed());
        }
        scroll.connect_value_changed({
            let changed = changed.clone();
            move |_| changed()
        });
        lock_on_connect.connect_active_notify(move |_| changed());
        save.connect_clicked({
            let weak = Rc::downgrade(self);
            move |_| {
                if let Some(this) = weak.upgrade() {
                    let terminal = terminal
                        .selected()
                        .checked_sub(1)
                        .and_then(|index| installed.get(index as usize))
                        .map_or("auto", |(id, _)| id);
                    this.manage(
                        Request::SaveSettings {
                            default_port: port.text().into(),
                            default_username: user.text().into(),
                            auto_lock_seconds: timeouts[timeout.selected() as usize].1,
                            terminal: terminal.into(),
                            lock_on_connect: lock_on_connect.is_active(),
                            embedded: embedded(),
                        },
                        |this, result| {
                            if result.is_ok() {
                                this.message("");
                            }
                        },
                    );
                }
            }
        });
        self.settings_page.append(&section_separator());
        let transfer = section("Import and Export");
        self.settings_page.append(&transfer);
        let import = button("Import config");
        control_width(&import);
        import.connect_clicked({
            let weak = Rc::downgrade(self);
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.navigate(Route::Import);
                }
            }
        });
        transfer.append(&row("OpenSSH configuration", &import));
        let export = button("Export backup");
        control_width(&export);
        export.connect_clicked({
            let weak = Rc::downgrade(self);
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.choose_file("Export encrypted SSH backup", true, |this, path| {
                        this.operation(
                            move |backend| {
                                backend.refresh()?;
                                let parent = path.parent().ok_or_else(|| {
                                    window::Problem::Error("Invalid backup path".into())
                                })?;
                                let mut file = tempfile::NamedTempFile::new_in(parent)
                                    .map_err(|e| window::Problem::Error(e.to_string()))?;
                                let data = serde_json::to_vec(backend.index()?)
                                    .map_err(|e| window::Problem::Error(e.to_string()))?;
                                file.write_all(&data)
                                    .and_then(|()| file.as_file().sync_all())
                                    .map_err(|e| window::Problem::Error(e.to_string()))?;
                                file.persist_noclobber(path)
                                    .map_err(|e| window::Problem::Error(e.to_string()))?;
                                Ok(backend.state(false)?)
                            },
                            |this, result| {
                                if result.is_ok() {
                                    this.message("Encrypted backup exported.");
                                }
                            },
                        );
                    });
                }
            }
        });
        transfer.append(&row("Encrypted backup", &export));
        let restore = button("Restore backup");
        control_width(&restore);
        restore.connect_clicked({
            let weak = Rc::downgrade(self);
            move |_| if let Some(this) = weak.upgrade() {
                this.choose_file("Choose encrypted SSH backup", false, |this, path| {
                    this.confirm("Replace the saved hosts, settings and credential vault with this backup?",
                        Confirmation::Restore, move |this| {
                            this.secrets("Verify SSH backup", &["Backup master password (if set)"], "Restore backup",
                                move |this, mut secrets| {
                                    let password = secrets.pop().expect("backup password field");
                                    this.operation(move |backend| {
                                        Ok(backend.restore_backup(&path, password)?)
                                    }, |this, result| if result.is_ok() { this.message("Backup restored."); });
                                });
                        });
                });
            }
        });
        transfer.append(&row("Saved backup", &restore));
    }

    pub fn focus_vault(&self) {
        let mut next = self.settings_page.first_child();
        while let Some(child) = next {
            if child.widget_name() == "ssh-vault-controls" {
                if let Some(button) = child.last_child().and_then(|row| row.last_child()) {
                    button.grab_focus();
                }
                break;
            }
            next = child.next_sibling();
        }
    }
}
