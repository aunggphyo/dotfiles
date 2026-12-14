use super::{
    window::{Manager, Problem},
    *,
};
use crate::workflows::ssh::{
    Secret,
    identities::{self, Identity},
    read_private_key,
};

impl Manager {
    pub fn load_keys(self: &Rc<Self>) {
        if !self.unlocked.get() {
            return;
        }
        let mut paths = self.key_files.borrow().clone();
        paths.extend(self.key_refs.borrow().iter().cloned());
        paths.sort();
        paths.dedup();
        let initial = paths.clone();
        let this = self.clone();
        glib::spawn_future_local(async move {
            let Ok(keys) = gio::spawn_blocking(move || {
                paths
                    .into_iter()
                    .map(identities::inspect)
                    .collect::<Vec<_>>()
            })
            .await
            else {
                return;
            };
            let mut current = this.key_files.borrow().clone();
            current.extend(this.key_refs.borrow().iter().cloned());
            current.sort();
            current.dedup();
            if this.unlocked.get() && current == initial && !this.closed.get() {
                this.render_keys(keys);
            }
        });
    }

    fn render_keys(self: &Rc<Self>, keys: Vec<Identity>) {
        clear(&self.keys_page);
        let import = icon_button("file-input", "Import key");
        let generate = icon_button("key-round", "Generate key");
        import.connect_clicked({
            let weak = Rc::downgrade(self);
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.import_key();
                }
            }
        });
        generate.connect_clicked({
            let weak = Rc::downgrade(self);
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.generate_key();
                }
            }
        });
        let header = padded();
        header.append(&toolbar("SSH Keys", &[&import, &generate]));
        if keys.is_empty() {
            header.append(&muted("No SSH identity files found."));
        }
        self.keys_page.append(&header);
        for key in keys {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            row.add_css_class("ssh-key-row");
            let glyph = outline("key-round", 20);
            glyph.set_valign(gtk::Align::Center);
            row.append(&glyph);
            let info = gtk::Box::new(gtk::Orientation::Vertical, 2);
            info.set_hexpand(true);
            let path = std::path::Path::new(&key.path);
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("SSH identity");
            let name = ellipsized(name);
            name.add_css_class("ssh-item-title");
            info.append(&name);
            let description = ellipsized(&format!("{} · {}", key.kind, key.fingerprint));
            description.add_css_class("ssh-muted");
            info.append(&description);
            let managed = self.key_refs.borrow().contains(&key.path);
            let status = if !key.exists {
                "File unavailable"
            } else if managed {
                "Registered identity"
            } else {
                "Discovered identity"
            };
            let location = ellipsized(&format!("{status} · {}", identity_location(&key.path)));
            location.add_css_class("ssh-muted");
            location.set_tooltip_text(Some(&key.path));
            info.append(&location);
            row.append(&info);
            let copy = icon_button("copy", "Copy public key");
            copy.set_valign(gtk::Align::Center);
            copy.set_sensitive(key.public.is_some());
            let weak = Rc::downgrade(self);
            copy.connect_clicked(move |button| {
                if weak.upgrade().is_some_and(|this| this.unlocked.get())
                    && let Some(public) = key.public.as_ref()
                {
                    gtk::prelude::WidgetExt::display(button)
                        .clipboard()
                        .set_text(public);
                }
            });
            row.append(&copy);
            if managed {
                let remove = icon_button("trash-2", "Remove key reference");
                remove.add_css_class("destructive-action");
                remove.set_valign(gtk::Align::Center);
                let weak = Rc::downgrade(self);
                remove.connect_clicked(move |_| {
                    if let Some(this) = weak.upgrade() {
                        let path = key.path.clone();
                        this.confirm(
                            "Remove this identity reference? The key files will stay on disk.",
                            Confirmation::RemoveReference,
                            move |this| {
                                this.operation(
                                    Notice::Removed,
                                    move |backend| {
                                        let mut next = backend.index()?.clone();
                                        next.identities.remove(&path);
                                        backend.commit(next)?;
                                        Ok(backend.state(false)?)
                                    },
                                    |this, result| {
                                        if result.is_ok() {
                                            this.load_keys();
                                        }
                                    },
                                );
                            },
                        );
                    }
                });
                row.append(&remove);
            }
            let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
            content.add_css_class("ssh-key-content");
            content.append(&row);
            self.keys_page.append(&section_separator());
            self.keys_page.append(&content);
        }
    }

    pub fn import_key(self: &Rc<Self>) {
        self.choose_file(
            "Register a private SSH identity file",
            false,
            |this, path| {
                this.operation(
                    Notice::Key,
                    move |backend| {
                        let canonical = path
                            .canonicalize()
                            .map_err(|e| Problem::Error(e.to_string()))?;
                        let path = canonical
                            .to_str()
                            .ok_or_else(|| Problem::Error("Invalid identity path".into()))?;
                        drop(read_private_key(path, Secret::default())?);
                        let mut next = backend.index()?.clone();
                        next.identities.insert(path.into());
                        backend.commit(next)?;
                        Ok(backend.state(false)?)
                    },
                    |this, result| {
                        if result.is_ok() {
                            this.load_keys();
                        }
                    },
                );
            },
        );
    }

    fn generate_key(self: &Rc<Self>) {
        let name = gtk::Entry::builder().placeholder_text("id_arch").build();
        let pass = gtk::PasswordEntry::builder().show_peek_icon(true).build();
        let confirm = gtk::PasswordEntry::builder().show_peek_icon(true).build();
        let body = padded();
        body.append(&field("Key name", &name));
        body.append(&field("Passphrase", &pass));
        body.append(&field("Confirm passphrase", &confirm));
        self.prompt(
            "Generate Ed25519 key",
            "key-round",
            &body,
            "Generate key",
            move |this| {
                let name = name.text().trim().to_owned();
                let password = Secret::new(pass.text().as_bytes().to_vec());
                let confirmation = Secret::new(confirm.text().as_bytes().to_vec());
                pass.set_text("");
                confirm.set_text("");
                if password != confirmation {
                    this.message("Key passphrases differ.");
                    return;
                }
                this.operation(
                    Notice::Generated,
                    move |backend| {
                        let (dir, path) = identities::generate(&name, password)?;
                        let mut next = backend.index()?.clone();
                        next.identities.insert(
                            path.to_str()
                                .ok_or_else(|| Problem::Error("Invalid identity path".into()))?
                                .into(),
                        );
                        backend.commit(next)?;
                        let _ = dir.keep();
                        Ok(backend.state(false)?)
                    },
                    |this, result| {
                        if result.is_ok() {
                            this.load_keys();
                        }
                    },
                );
            },
        );
    }
}
