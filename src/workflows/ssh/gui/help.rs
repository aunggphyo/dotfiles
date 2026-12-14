//! Local, reusable Help pages. No form data or vault contents enter examples.
use super::{window::Manager, *};
use crate::workflows::ssh::{Host, Index, KEYHINTS_TREE};
use std::{io::Write, path::Path};

const CONFIG: &str = "Host development
    HostName dev.example.com
    User developer
    Port 22
    IdentityFile ~/.ssh/id_ed25519

Host production
    HostName prod.example.com
    User deploy
    Port 2222
    IdentityFile ~/.ssh/id_ed25519
";

// Serialize the same types as export. Omit optional defaults so the sample
// stays small and never depends on this user's preferences.
fn backup_example() -> String {
    let mut index = Index::default();
    index.hosts.insert(
        "development".into(),
        Host {
            alias: "development".into(),
            hostname: "dev.example.com".into(),
            user: "developer".into(),
            port: Some(22),
            ..Default::default()
        },
    );
    let mut data = serde_json::to_value(index).unwrap();
    data.as_object_mut().unwrap().remove("settings");
    serde_json::to_string_pretty(&data).unwrap() + "\n"
}

struct Topic {
    icon: &'static str,
    title: &'static str,
    summary: &'static str,
    sections: &'static [(&'static str, &'static str)],
}
const TOPICS: &[Topic] = &[
    Topic {
        icon: "server",
        title: "Getting started",
        summary: "Create a vault, add a host and make your first connection",
        sections: &[
            (
                "1   Unlock SSH Manager",
                "On first use, create and confirm a master password. After that, unlock with the same password. Keep a separate safe record of it.",
            ),
            (
                "2   Add a host",
                "In Hosts, choose +. Give the host a unique name and enter its hostname or IP address. Set the port (usually 22) and remote username. Check Connection Defaults in Settings if these are prefilled.",
            ),
            (
                "3   Choose authentication",
                "Choose SSH agent / config for a key already available to OpenSSH, SSH identity file for a local private key, Password for a username and password, or SSH key in vault to store an encrypted copy. See Authentication and SSH keys for details.",
            ),
            (
                "4   Save and connect",
                "Choose Save changes, select the host and click Connect. For a new server, verify its fingerprint with the administrator and enroll the verified key in OpenSSH first. Unknown or changed keys are rejected.",
            ),
            (
                "5   Work in a session",
                "Choose In-app or External under Settings → Default connection mode. In-app sessions appear in Sessions. Select a tab or pane to see its status. If Lock after connecting is enabled, unlock the vault again to access the session.",
            ),
        ],
    },
    Topic {
        icon: "key-round",
        title: "Authentication and SSH keys",
        summary: "Agent, identity files, passwords and encrypted keys",
        sections: &[
            (
                "SSH agent / config",
                "OpenSSH uses your loaded identities and configuration. The server must authorize your public key. Leave the username blank only if OpenSSH can supply it. Hosts discovered directly from ~/.ssh/config use their OpenSSH options until managed here.",
            ),
            (
                "SSH identity file",
                "Select an existing private key on this machine. The host stores its path. Keep the file available with restricted permissions and supply its passphrase when requested.",
            ),
            (
                "Password",
                "Enter a username and the remote account password. The server must allow password authentication. The vault stores the encrypted password. Leave a saved password blank when editing to keep it.",
            ),
            (
                "SSH key in vault",
                "Choose a private key file and enter its passphrase if needed. The vault stores an encrypted copy of the key and any supplied passphrase. OpenSSH uses a temporary local agent for this key. A missing passphrase may be requested when connecting.",
            ),
            (
                "SSH Keys",
                "Import registers a local private key path. It does not copy the key into the vault. Choose a regular private key file up to 1 MiB, not a .pub file. Generate creates an Ed25519 key pair under ~/.ssh and requires a matching passphrase of at least five characters. Removing a reference leaves the files on disk.",
            ),
        ],
    },
    Topic {
        icon: "terminal",
        title: "Terminal sessions",
        summary: "Tabs, split panes, search, keepalives and reconnection",
        sections: &[
            (
                "Tabs and panes",
                "Click + after the tabs and choose a saved host. You can open the same host more than once. Each in-app pane runs its own OpenSSH process in a VTE pseudo-terminal (PTY) with independent shell state, dimensions and scrollback.",
            ),
            (
                "Split and resize",
                "Split vertical opens a session to the same host beside the focused pane. Split horizontal places it below. Drag the divider to resize. Hover a pane and use × or Close pane to remove only that pane. A tab’s × closes all its panes. Review active connection prompts carefully.",
            ),
            (
                "Search and disconnect",
                "Select a pane and choose Search terminal. Enter text and use the arrows to move between matches. Escape closes search. Disconnect ends the selected connection while leaving the terminal available for review.",
            ),
            (
                "Background connections",
                "Switching tabs, moving to another workspace or unfocusing the window keeps the SSH processes running. OpenSSH uses ServerAliveInterval 30, ServerAliveCountMax 3 and TCPKeepAlive yes when not overridden by SSH configuration. Network loss, sleep and server policies can still end a connection.",
            ),
            (
                "Reconnect",
                "After a failure, check the network, unlock the vault if needed and choose Reconnect. This creates a new SSH connection. Existing scrollback can remain, but the old remote shell and running programs are not restored automatically.",
            ),
        ],
    },
    Topic {
        icon: "lock-keyhole",
        title: "Credential Vault and security",
        summary: "Local storage, encryption, inactivity and host verification",
        sections: &[
            (
                "What stays local",
                "SSH Manager reads ~/.ssh/config and stores its managed data in $XDG_DATA_HOME/arch-ssh/hosts-v1.json, normally ~/.local/share/arch-ssh/hosts-v1.json. Hostnames, usernames, aliases, ports, key paths, hidden hosts and settings are readable metadata.",
            ),
            (
                "What the master password protects",
                "Argon2id derives a 256-bit key with a random salt, 64 MiB of memory and three passes. XChaCha20-Poly1305 encrypts stored passwords and imported key material with a fresh nonce and binds each credential to its host details. There is no master password recovery. Changing it does not change older backups.",
            ),
            (
                "What reaches the server",
                "OpenSSH sends the remote username and authentication exchange over the SSH transport. Password login supplies the account password to the server. Public-key login sends a public key and proof of possession. The private key, key passphrase and vault master password stay local. Terminal input and commands reach the remote shell.",
            ),
            (
                "Server identity",
                "Strict host key checking is enabled. Compare the server fingerprint through a trusted channel before adding it to known_hosts. If a key changes, stop and confirm the change with the administrator before updating that specific entry.",
            ),
            (
                "When the vault locks",
                "Settings → Auto-lock measures inactivity using keyboard, pointer and scroll interactions in SSH Manager. Terminal output and keepalives do not reset it. On close disables the inactivity timer. The bottom lock button locks immediately. Lock after connecting is independent.",
            ),
            (
                "While locked",
                "The manager clears its unlocked vault key and hides protected views. Pending connections can be stopped. Established sessions continue in the background. Unlock to regain access. Closing the manager can disconnect in-app sessions.",
            ),
        ],
    },
    Topic {
        icon: "file-input",
        title: "Plain Configuration Import",
        summary: "OpenSSH and JSON fields, authentication and plaintext safety",
        sections: &[
            (
                "Choose a file",
                "Use Hosts → Import or Settings → Import config. Auto Detect checks the contents. Plain Configuration rejects encrypted files. Choose a trusted file up to 64 MiB, review the preview and choose Import. No connection starts. See Import examples for editable files.",
            ),
            (
                "OpenSSH config or .conf",
                "No extension is required. Use literal Host aliases followed by optional HostName (defaults to alias), User, Port (1–65535) and IdentityFile. Repeated aliases use the first value per field. Wildcards and invalid hosts are skipped. Match ends a block. Include can read additional files relative to ~/.ssh. Only these fields are copied. Use the host editor for passwords.",
            ),
            (
                "Plain JSON",
                "Supply hosts keyed by unique display name and hidden (use an empty array). Each host needs alias, hostname, user (may be empty for key login) and auth (key or password). Optional port is a number. For key login omit identity_file to use SSH configuration or supply a path. For password login supply a username and a nonempty password string. Omit header and credential or use null. Optional identities lists external paths. Settings and hidden aliases are ignored in plain mode. CSV and raw private keys are unsupported.",
            ),
            (
                "Protect plaintext files",
                "Passwords in JSON are readable by anyone with file access. The preview warns before saving them encrypted in your current vault. Protect or remove the source file and any copies. For private keys use the host editor. Review host addresses and external paths before connecting.",
            ),
        ],
    },
    Topic {
        icon: "history",
        title: "Encrypted Backup Import",
        summary: "Restore a current or legacy backup into an unlocked vault",
        sections: &[
            (
                "Unlock the destination",
                "Create a vault on a new installation or unlock your existing one. In Settings choose Restore backup, or use Import config → Auto Detect. Select a trusted backup and enter the master password from the time of export. The destination password can differ. Imported credentials are encrypted again for your current vault.",
            ),
            (
                "Review conflicts",
                "Skip duplicates keeps existing names. Merge fills missing fields on compatible entries with the same alias and destination and preserves stored credentials. Replace matching entries requires confirmation and can replace credentials. Unrelated hosts stay in place. Registered key paths are combined. Select Restore preferences and hidden aliases to apply backed-up settings, including auto-lock, and add hidden aliases.",
            ),
            (
                "Compatibility and failures",
                "Version 1 encrypted archives and older unversioned vault indexes are supported. Older files expose metadata and only authenticate vault credentials. Use trusted originals. Check the original password and file integrity if verification fails. Unsupported versions require a compatible application. Failed verification leaves the vault unchanged.",
            ),
        ],
    },
    Topic {
        icon: "file-output",
        title: "Encrypted Backup Export",
        summary: "Create and protect a versioned SSH Manager backup",
        sections: &[
            (
                "Save a backup",
                "Unlock the vault. Under Settings → Import and Export choose Export backup and a new filename such as arch-ssh-backup.json. Keep a separate protected copy and retain the master password used at export. There is no password recovery.",
            ),
            (
                "What travels with you",
                "The archive includes managed hosts, passwords, vault-managed private keys and their stored passphrases, preferences, hidden aliases and registered identity paths. External key files, ~/.ssh/config, known_hosts and terminal sessions are excluded. Transfer external files securely and verify paths separately.",
            ),
            (
                "Protection",
                "Version 1 encrypts and authenticates the full index with XChaCha20-Poly1305 and a fresh nonce. The vault key is derived with Argon2id (64 MiB, three passes, one lane). Format, version, crypto parameters, salt and nonce remain readable. Changing your master password does not update previous exports.",
            ),
        ],
    },
    Topic {
        icon: "file-output",
        title: "Import examples",
        summary: "Copy or save plain configurations and generate an encrypted demonstration backup",
        sections: &[],
    },
    Topic {
        icon: "columns-2",
        title: "Keyboard shortcuts",
        summary: "Host management, vault settings and terminal controls",
        sections: &[],
    },
    Topic {
        icon: "circle-help",
        title: "Troubleshooting",
        summary: "Connection, authentication, vault and import errors",
        sections: &[
            (
                "Connection refused",
                "Check the address and port. Ask whether the SSH service is listening on that interface and whether the firewall permits your connection.",
            ),
            (
                "Connection timed out",
                "Check DNS, network access, VPN and routing. Confirm that the server is reachable from your current network.",
            ),
            (
                "Authentication failed or permission denied",
                "Verify the remote username and permitted authentication methods. Check the authorized public key or saved password. If a command fails after login, check remote file and account permissions.",
            ),
            (
                "Invalid SSH key",
                "Choose the private key instead of its public counterpart. Verify the key format, file permissions, size and passphrase. Re-select a file that has moved.",
            ),
            (
                "Host key verification failed",
                "Check the host and port. Obtain the expected fingerprint independently. Investigate any unexpected change before modifying known_hosts. Keep verification enabled.",
            ),
            (
                "Unexpected disconnection",
                "Check network changes and server idle limits. Reconnect starts a fresh connection. For work that must survive disconnects, consider a remote terminal multiplexer.",
            ),
            (
                "Unexpected vault lock",
                "Check both Auto-lock and Lock after connecting. Unlock to return to established sessions. Background output does not count as user input.",
            ),
            (
                "Invalid import file",
                "Use Auto Detect for OpenSSH, plain JSON or encrypted backups. Check for duplicate aliases, wildcards, malformed hostnames and unreadable files. Review the examples for valid structures.",
            ),
            (
                "Incorrect backup password",
                "Use the master password in effect when the file was exported. A newer password cannot unlock an older backup. Keep the original file and retry with a verified password.",
            ),
            (
                "Unsupported backup version",
                "The importer supports encrypted v1 and legacy vault JSON. Incompatible or damaged data can fail to load. Keep the original and export again from a compatible SSH Manager installation.",
            ),
        ],
    },
];

fn save(path: &Path, text: &str) -> std::io::Result<()> {
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().ok_or(std::io::ErrorKind::InvalidInput)?)?;
    file.write_all(text.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path)?;
    Ok(())
}

fn paragraph(panel: &gtk::Box, title: &str, body: &str) {
    let heading = label(title);
    heading.add_css_class("ssh-section-title");
    panel.append(&heading);
    let text = label(body);
    text.set_wrap(true);
    text.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    text.set_selectable(true);
    text.set_max_width_chars(90);
    panel.append(&text);
}

fn example(
    panel: &gtk::Box,
    m: &Rc<Manager>,
    filename: &'static str,
    description: &str,
    text: String,
) {
    let copy = button("Copy Example");
    set_action_caption(&copy, "copy", "Copy Example");
    let save_button = button("Save Example");
    set_action_caption(&save_button, "save", "Save Example");
    panel.append(&toolbar(filename, &[&copy, &save_button]));
    panel.append(&muted(description));
    let code = label(text.trim_end());
    code.set_selectable(true);
    code.add_css_class("ssh-help-code");
    panel.append(&code);
    let weak = Rc::downgrade(m);
    let copied = text.clone();
    copy.connect_clicked(move |b| {
        b.clipboard().set_text(&copied);
        if let Some(m) = weak.upgrade() {
            Notice::Copied.report(&m, true);
        }
    });
    let weak = Rc::downgrade(m);
    save_button.connect_clicked(move |_| {
        if let Some(m) = weak.upgrade() {
            let text = text.clone();
            m.file_dialog("Save import example", Some(filename), move |m, path| {
                let weak = Rc::downgrade(m);
                glib::spawn_future_local(async move {
                    let notice = Notice::Example(path.clone());
                    let ok = matches!(
                        gio::spawn_blocking(move || save(&path, &text)).await,
                        Ok(Ok(()))
                    );
                    if let Some(m) = weak.upgrade() {
                        notice.report(&m, ok);
                    }
                });
            });
        }
    });
}

pub(super) fn page(m: &Rc<Manager>) -> gtk::Stack {
    let pages = gtk::Stack::builder()
        .hhomogeneous(false)
        .vhomogeneous(false)
        .build();
    let index = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let heading = toolbar("Help & Documentation", &[]);
    heading.add_css_class("ssh-pad");
    let search = gtk::SearchEntry::builder()
        .placeholder_text("Search help")
        .build();
    heading.append(&search);
    index.append(&heading);
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    index.append(&scrolled(&list));
    pages.add_named(&index, Some("index"));
    let mut rows = vec![];
    for topic in TOPICS {
        let row = gtk::Box::new(gtk::Orientation::Vertical, 0);
        row.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let open = gtk::Button::new();
        open.add_css_class("ssh-help-row");
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        line.append(&outline(topic.icon, 18));
        let captions = gtk::Box::new(gtk::Orientation::Vertical, 3);
        captions.set_hexpand(true);
        let title = label(topic.title);
        title.add_css_class("ssh-section-title");
        captions.append(&title);
        let hint = muted(topic.summary);
        hint.set_ellipsize(gtk::pango::EllipsizeMode::End);
        captions.append(&hint);
        line.append(&captions);
        line.append(&icon("chevron-right"));
        open.set_child(Some(&line));
        row.append(&open);
        list.append(&row);
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        header.add_css_class("ssh-pad");
        let back = icon_button("chevron-left", "Back to Help");
        header.append(&back);
        header.append(&toolbar(topic.title, &[]));
        body.append(&header);
        let article = gtk::Box::new(gtk::Orientation::Vertical, 0);
        body.append(&scrolled(&article));
        let mut keywords = format!("{} {}", topic.title, topic.summary);
        for (title, text) in topic.sections {
            keywords.push_str(&format!(" {title} {text}"));
            article.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            let section = padded();
            paragraph(&section, title, text);
            article.append(&section);
        }
        if topic.title == "Import examples" {
            for (filename, description, text) in [
                (
                    "hosts.conf",
                    "Use Import config. Replace the example addresses and key paths before connecting.",
                    CONFIG.to_string(),
                ),
                (
                    "arch-ssh-example.json",
                    "Use Plain Configuration for this credential-free JSON example.",
                    backup_example(),
                ),
            ] {
                article.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
                let panel = padded();
                example(&panel, m, filename, description, text);
                article.append(&panel);
            }
            article.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            let panel = padded();
            paragraph(
                &panel,
                "Encrypted demonstration backup",
                "Choose a new file and set a sample password. Restore with that password to import one fictional host. Never use a real login password for this example.",
            );
            let generate = button("Generate Sample Backup");
            generate.set_halign(gtk::Align::Start);
            let weak = Rc::downgrade(m);
            generate.connect_clicked(move |_| {
                if let Some(m) = weak.upgrade() {
                    m.generate_sample()
                }
            });
            panel.append(&generate);
            article.append(&panel);
        } else if topic.title == "Keyboard shortcuts" {
            for (key, action) in KEYHINTS_TREE
                .lines()
                .skip(3)
                .filter_map(|l| l.get("    ├── ".len()..)?.split_once('\t'))
                .map(|(k, a)| (k.to_owned(), a))
                .chain(sessions::terminal_shortcuts())
            {
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
                row.add_css_class("ssh-pad");
                let left = label(action);
                left.set_hexpand(true);
                row.append(&left);
                row.append(&label(&key));
                article.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
                article.append(&row);
                keywords.push_str(&format!(" {key} {action}"));
            }
            let note = padded();
            paragraph(
                &note,
                "Shortcut scope",
                "Host and settings shortcuts yield to terminal input in Sessions. Use the bottom lock button to lock immediately. Use the toolbar for a horizontal split.",
            );
            article.append(&note);
        }
        pages.add_named(&body, Some(topic.title));
        let weak = pages.downgrade();
        open.connect_clicked(move |_| {
            if let Some(p) = weak.upgrade() {
                p.set_visible_child_name(topic.title);
            }
        });
        let weak = pages.downgrade();
        back.connect_clicked(move |_| {
            if let Some(p) = weak.upgrade() {
                p.set_visible_child_name("index");
            }
        });
        rows.push((row, keywords.to_lowercase()));
    }
    let empty = muted("No matching topics");
    empty.add_css_class("ssh-pad");
    empty.set_visible(false);
    list.append(&empty);
    search.connect_search_changed(move |s| {
        let term = s.text().trim().to_lowercase();
        let mut any = false;
        for (row, text) in &rows {
            let found = text.contains(&term);
            row.set_visible(found);
            any |= found;
        }
        empty.set_visible(!any);
    });
    pages
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflows::ssh::ui::{Backend, Request, SecretText};
    use std::{path::PathBuf, time::Duration};

    fn sandbox() -> PathBuf {
        let root = PathBuf::from(std::env::var_os("ARCH_SSH_GUI_FIXTURE").expect("isolated home"));
        assert_eq!(crate::common::home().unwrap(), root);
        assert_eq!(
            crate::workflows::ssh::Store::load().unwrap().0.file_path(),
            root.join(".local/share/arch-ssh/hosts-v1.json")
        );
        assert!(!root.join(".local/share/arch-ssh/hosts-v1.json").exists());
        root
    }
    #[test]
    #[ignore = "requires an empty isolated ARCH_SSH_GUI_FIXTURE home"]
    fn import_examples_and_restore() {
        let home = sandbox();
        let mut backend = Backend::new(std::sync::Arc::new(|| {})).unwrap();
        let unlock = || Request::Unlock {
            master: SecretText::new("fixture-master"),
            confirm: Some(SecretText::new("fixture-master")),
        };
        backend.manage(unlock()).unwrap();
        let config = home.join("hosts.conf");
        save(&config, CONFIG).unwrap();
        assert!(save(&config, "replacement").is_err());
        use crate::workflows::ssh::vault::backup::{Policy, read};
        for expected in [2, 0] {
            let plan = read(&config, 0)
                .unwrap()
                .prepare(&backend, SecretText::default())
                .unwrap();
            assert_eq!(
                plan.apply(&mut backend, Policy::Skip, false).unwrap(),
                expected
            );
        }
        assert_eq!(
            backend.index().unwrap().hosts["production"].port,
            Some(2222)
        );
        let json = home.join("example.json");
        save(&json, &backup_example()).unwrap();
        let plan = read(&json, 1)
            .unwrap()
            .prepare(&backend, SecretText::default())
            .unwrap();
        plan.apply(&mut backend, Policy::Replace, false).unwrap();
        assert_eq!(
            backend.index().unwrap().hosts["development"].hostname,
            "dev.example.com"
        );
        assert!(backend.index().unwrap().has_vault());
    }

    async fn capture(window: &gtk::Window, name: &str) {
        let Some(dir) = std::env::var_os("ARCH_SSH_SCREENSHOTS") else {
            return;
        };

        let paintable = gtk::WidgetPaintable::new(Some(window));
        for _ in 0..12 {
            window.queue_draw();
            wait(35).await;
            let snapshot = gtk::Snapshot::new();
            paintable.snapshot(&snapshot, window.width() as f64, window.height() as f64);
            if let Some(node) = snapshot.to_node() {
                window
                    .renderer()
                    .unwrap()
                    .render_texture(&node, None)
                    .save_to_png(PathBuf::from(dir).join(name))
                    .unwrap();
                return;
            }
        }
        panic!("Window not rendered for {name}");
    }
    fn tooltip(root: &gtk::Widget, text: &str) -> Option<gtk::Widget> {
        if root.tooltip_text().as_deref() == Some(text) {
            return Some(root.clone());
        }
        let mut child = root.first_child();
        while let Some(w) = child {
            if let Some(hit) = tooltip(&w, text) {
                return Some(hit);
            }
            child = w.next_sibling();
        }
        None
    }
    fn find_label(root: &gtk::Widget, title: &str) -> Option<gtk::Label> {
        if let Some(l) = root.downcast_ref::<gtk::Label>()
            && l.text() == title
        {
            return Some(l.clone());
        }
        let mut child = root.first_child();
        while let Some(w) = child {
            if let Some(label) = find_label(&w, title) {
                return Some(label);
            }
            child = w.next_sibling();
        }
        None
    }
    fn click(root: &gtk::Widget, title: &str) {
        find_label(root, title)
            .unwrap()
            .ancestor(gtk::Button::static_type())
            .unwrap()
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
    }
    async fn wait(ms: u64) {
        glib::timeout_future(Duration::from_millis(ms)).await;
    }
    #[test]
    #[ignore = "requires private session bus, Wayland and empty ARCH_SSH_GUI_FIXTURE home"]
    fn help_navigation_and_notifications() {
        let home = sandbox();
        gtk::init().unwrap();
        let app = gtk::Application::new(Some(APP_ID), gio::ApplicationFlags::NON_UNIQUE);
        app.register(gio::Cancellable::NONE).unwrap();
        let bus = app.dbus_connection().unwrap();
        assert!(
            !bus.call_sync(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "NameHasOwner",
                Some(&("org.freedesktop.Notifications",).to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                1000,
                gio::Cancellable::NONE
            )
            .unwrap()
            .child_get::<bool>(0)
        );
        glib::MainContext::default().block_on(async {
            let _daemon = crate::notify::dbus::Daemon::start(&app).unwrap();
            let m = Manager::new(&app, Route::Hosts);
            m.present(false);
            while m.is_busy() {
                wait(25).await;
            }
            m.unlock_screen.password.set_text("fixture-master");
            m.unlock_screen.confirmation.set_text("fixture-master");
            m.submit_unlock();
            while m.is_busy() {
                wait(25).await;
            }
            assert!(m.unlocked.get());
            tooltip(m.window.upcast_ref(), "Help")
                .unwrap()
                .downcast::<gtk::ToggleButton>()
                .unwrap()
                .emit_clicked();
            wait(450).await;
            let help = m
                .stack
                .visible_child()
                .and_downcast::<gtk::Stack>()
                .unwrap();
            assert_eq!(help.visible_child_name().as_deref(), Some("index"));
            capture(m.window.upcast_ref(), "help.png").await;
            click(help.visible_child().unwrap().as_ref(), "Import examples");
            wait(400).await;
            assert_eq!(
                help.visible_child_name().as_deref(),
                Some("Import examples")
            );
            capture(m.window.upcast_ref(), "examples.png").await;
            let example = help.visible_child().unwrap();
            let scroll = example
                .last_child()
                .and_downcast::<gtk::ScrolledWindow>()
                .unwrap();
            let adjust = scroll.vadjustment();
            adjust.set_value(adjust.upper() - adjust.page_size());
            wait(150).await;
            capture(m.window.upcast_ref(), "json.png").await;
            adjust.set_value(0.);
            click(&example, "Copy Example");
            wait(400).await;
            assert_eq!(
                example
                    .clipboard()
                    .read_text_future()
                    .await
                    .unwrap()
                    .unwrap()
                    .as_str(),
                CONFIG
            );
            let popup = || {
                app.windows()
                    .into_iter()
                    .find(|w| w.is_mapped() && w.has_css_class("arch-notify-surface"))
                    .unwrap()
            };
            assert!(find_label(popup().upcast_ref(), "Example copied").is_some());
            wait(2100).await;
            click(&example, "Save Example");
            wait(500).await;
            let dialog = gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Window>().ok())
                .find(|w| w.title().as_deref() == Some("Save import example"))
                .unwrap();
            click(dialog.upcast_ref(), "Export");
            wait(550).await;
            assert_eq!(
                std::fs::read_to_string(home.join("hosts.conf")).unwrap(),
                CONFIG
            );
            wait(1900).await;
            let path = home.join("arch-ssh-backup.json");
            let index = crate::workflows::ssh::Store::load().unwrap().1;
            save(&path, &serde_json::to_string(&index).unwrap()).unwrap();
            Notice::Backup(path).report(&m, true);
            wait(450).await;
            let notification = popup();
            assert!(find_label(notification.upcast_ref(), "Backup exported").is_some());
            assert!(tooltip(notification.upcast_ref(), "Open Folder").is_some());
            capture(&notification, "notification.png").await;
            wait(2000).await;
            Notice::Preview.report(&m, false);
            wait(450).await;
            assert!(find_label(popup().upcast_ref(), "Import failed").is_some());
            capture(&popup(), "error.png").await;
            let mut body = find_label(popup().upcast_ref(), "Import failed")
                .unwrap()
                .upcast::<gtk::Widget>();
            while !body.has_css_class("notification-default-action") {
                body = body.parent().unwrap();
            }
            let click = body
                .observe_controllers()
                .iter::<glib::Object>()
                .flatten()
                .find_map(|c| c.downcast::<gtk::GestureClick>().ok())
                .unwrap();
            m.window.set_visible(false);
            click.emit_by_name::<()>("released", &[&1i32, &2f64, &2f64]);
            wait(350).await;
            assert!(
                m.window.is_visible(),
                "default notification action presents the manager"
            );
            m.window.close();
        });
    }
}
