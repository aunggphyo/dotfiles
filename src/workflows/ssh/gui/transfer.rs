use super::{window::Manager, *};
use crate::workflows::ssh::{
    ui::{Backend, SecretText},
    vault::backup::{self, Plan, Policy, Source},
};

impl Manager {
    // Run parsing and key derivation on the existing serialized vault worker.
    fn transfer<T: Send + 'static>(
        self: &Rc<Self>,
        notice: Notice,
        job: impl FnOnce(&mut Backend) -> Result<T> + Send + 'static,
        after: impl FnOnce(&Rc<Self>, T) + 'static,
    ) {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.operation(
            notice,
            move |b| {
                let output = job(b)?;
                let _ = tx.send(output);
                Ok(b.state(false)?)
            },
            move |m, result| {
                if result.is_ok()
                    && m.unlocked.get()
                    && let Ok(value) = rx.try_recv()
                {
                    after(m, value)
                }
            },
        );
    }
    pub fn import_config(self: &Rc<Self>) {
        let body = padded();
        let (control, model) =
            select::plain(&["Auto Detect", "Plain Configuration", "Encrypted Backup"]);
        body.append(&field("Import mode", &control));
        self.prompt(
            "Import SSH data",
            "file-input",
            &body,
            "Choose file",
            move |m| m.choose_import(model.selected()),
        );
    }
    pub fn choose_import(self: &Rc<Self>, mode: u32) {
        self.choose_file(
            "Choose SSH configuration or backup",
            false,
            move |m, path| {
                m.transfer(
                    Notice::Preview,
                    move |_| backup::read(&path, mode),
                    |m, source| {
                        if source.encrypted() {
                            m.secrets(
                                "Unlock backup",
                                &["Original backup password"],
                                "Preview",
                                move |m, mut fields| m.prepare_import(source, fields.remove(0)),
                            );
                        } else {
                            m.prepare_import(source, SecretText::default());
                        }
                    },
                );
            },
        );
    }
    fn prepare_import(self: &Rc<Self>, source: Source, pass: SecretText) {
        let notice = if source.encrypted() {
            Notice::Verify
        } else {
            Notice::Preview
        };
        self.transfer(notice, move |b| source.prepare(b, pass), Self::preview);
    }
    fn preview(self: &Rc<Self>, plan: Plan) {
        let body = padded();
        body.append(&label(&plan.summary));
        let (control, model) = select::plain(&[
            "Skip duplicates",
            "Merge configurations",
            "Replace matching entries",
        ]);
        body.append(&field("Matching host names", &control));
        body.append(&label(
            "Merge fills missing fields on compatible hosts only.",
        ));
        let prefs = gtk::CheckButton::with_label("Restore preferences and hidden aliases");
        if plan.encrypted {
            body.append(&prefs)
        }
        self.prompt("Import preview", "file-input", &body, "Import", move |m| {
            let policy = match model.selected() {
                1 => Policy::Merge,
                2 => Policy::Replace,
                _ => Policy::Skip,
            };
            let preferences = prefs.is_active();
            let apply = move |m: &Rc<Manager>| {
                let encrypted = plan.encrypted;
                m.transfer(
                    Notice::Apply,
                    move |b| plan.apply(b, policy, preferences),
                    move |m, count| {
                        let title = if encrypted { "Backup restored" } else { "Import completed" };
                        m.feedback.send(title, &format!("Hosts imported: {count}."), "success", None);
                    },
                );
            };
            if policy == Policy::Replace || preferences {
                let message = match (policy == Policy::Replace, preferences) {
                    (true, true) => "Replace matching hosts and credentials, restore preferences and add hidden aliases?",
                    (true, false) => "Replace matching hosts and their saved credentials?",
                    _ => "Replace preferences, including vault auto-lock, and add hidden aliases?",
                };
                m.confirm(message, Confirmation::Import, apply);
            } else {
                apply(m)
            }
        });
    }
    pub fn generate_sample(self: &Rc<Self>) {
        self.file_dialog(
            "Save demonstration backup (.json)",
            Some("arch-ssh-demonstration.json"),
            |m, path| {
                m.secrets(
                    "Demonstration backup",
                    &["Sample backup password"],
                    "Generate",
                    move |m, mut fields| {
                        m.transfer(
                            Notice::Example(path.clone()),
                            move |_| backup::sample(&path, fields.remove(0)),
                            |_, _| {},
                        );
                    },
                );
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    fn find<T: IsA<gtk::Widget> + glib::types::StaticType>(w: &gtk::Widget) -> Option<T> {
        if let Ok(hit) = w.clone().downcast::<T>() {
            return Some(hit);
        }
        let mut child = w.first_child();
        while let Some(w) = child {
            if let Some(hit) = find(&w) {
                return Some(hit);
            }
            child = w.next_sibling();
        }
        None
    }
    async fn wait() {
        glib::timeout_future(Duration::from_millis(50)).await
    }
    async fn dialog(title: &str) -> gtk::Window {
        for _ in 0..200 {
            wait().await;
            if let Some(w) = gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Window>().ok())
                .find(|w| w.is_visible() && w.title().as_deref() == Some(title))
            {
                return w;
            }
        }
        panic!("Missing dialog {title}")
    }
    fn accept(w: &gtk::Window) {
        w.child()
            .unwrap()
            .last_child()
            .unwrap()
            .last_child()
            .unwrap()
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
    }
    #[test]
    #[ignore = "requires isolated Wayland fixture"]
    #[allow(deprecated)] // Exercise the same local chooser as Manager::file_dialog.
    fn sample_backup_dialog_flow() {
        let home = std::path::PathBuf::from(std::env::var_os("ARCH_SSH_GUI_FIXTURE").unwrap());
        assert_eq!(crate::common::home().unwrap(), home);
        let vault = crate::workflows::ssh::Store::load().unwrap().0.file_path();
        assert_eq!(vault, home.join(".local/share/arch-ssh/hosts-v1.json"));
        assert!(!vault.exists());
        gtk::init().unwrap();
        let app = gtk::Application::new(None::<&str>, gio::ApplicationFlags::NON_UNIQUE);
        app.register(gio::Cancellable::NONE).unwrap();
        glib::MainContext::default().block_on(async {
            let m = Manager::new(&app, Route::Hosts);
            m.present(false);
            while m.is_busy() {
                wait().await;
            }
            m.unlock_screen.password.set_text("fixture-master");
            m.unlock_screen.confirmation.set_text("fixture-master");
            m.submit_unlock();
            while m.is_busy() {
                wait().await;
            }
            m.generate_sample();
            let save = dialog("Save demonstration backup (.json)").await;
            for _ in 0..8 {
                wait().await;
            }
            accept(&save);
            let prompt = dialog("Demonstration backup").await;
            find::<gtk::PasswordEntry>(prompt.upcast_ref())
                .unwrap()
                .set_text("sample-pass");
            accept(&prompt);
            while m.is_busy() {
                wait().await;
            }
            let file = home.join("arch-ssh-demonstration.json");
            assert!(file.exists());
            m.import_config();
            let mode = dialog("Import SSH data").await;
            assert!(find::<gtk::PasswordEntry>(mode.upcast_ref()).is_none());
            accept(&mode);
            let open = dialog("Choose SSH configuration or backup").await;
            find::<gtk::FileChooserWidget>(open.upcast_ref())
                .unwrap()
                .set_file(&gio::File::for_path(file))
                .unwrap();
            for _ in 0..8 {
                wait().await;
            }
            accept(&open);
            let verify = dialog("Unlock backup").await;
            find::<gtk::PasswordEntry>(verify.upcast_ref())
                .unwrap()
                .set_text("sample-pass");
            accept(&verify);
            let preview = dialog("Import preview").await;
            assert!(m.entries.borrow().is_empty());
            accept(&preview);
            while m.is_busy() {
                wait().await;
            }
            assert_eq!(m.entries.borrow()[0].name, "Demonstration host");
            assert!(m.unlocked.get());
        });
    }
}
