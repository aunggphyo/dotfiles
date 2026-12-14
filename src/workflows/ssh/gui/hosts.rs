use super::{window::Manager, *};
use crate::workflows::ssh::{
    ConfigWatch, Host, configured, home,
    ui::{HostItem, Request},
    valid_destination, valid_hostname, valid_username, visible,
};
use std::{cell::RefCell, collections::BTreeMap};

struct Row {
    item: HostItem,
    widget: gtk::ListBoxRow,
}

pub(super) struct Hosts {
    pub root: gtk::Paned,
    pub details: gtk::Box,
    pub search: gtk::SearchEntry,
    list: gtk::ListBox,
    empty: gtk::Label,
    rows: RefCell<BTreeMap<String, Row>>,
    add: gtk::Button,
    import: gtk::Button,
}

impl Hosts {
    pub fn new() -> Self {
        let root = gtk::Paned::new(gtk::Orientation::Horizontal);
        root.set_position(248);
        root.set_wide_handle(false);
        root.set_resize_start_child(false);
        root.set_shrink_start_child(true);
        root.set_shrink_end_child(false);
        let panel = padded();
        panel.add_css_class("ssh-host-list");
        let add = icon_button("plus", "Add host");
        let import = icon_button("file-input", "Import OpenSSH config");
        panel.append(&toolbar("Hosts", &[&add, &import]));
        let search = gtk::SearchEntry::builder()
            .placeholder_text("Search hosts")
            .build();
        search.set_search_delay(0);
        search.update_property(&[gtk::accessible::Property::Label("Search hosts")]);
        panel.append(&search);
        let list = gtk::ListBox::new();
        list.set_activate_on_single_click(false);
        let empty = muted("Loading hosts…");
        list.set_placeholder(Some(&empty));
        panel.append(&scrolled(&list));
        root.set_start_child(Some(&panel));
        let details = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.set_end_child(Some(&details));
        Self {
            root,
            details,
            search,
            list,
            empty,
            rows: Default::default(),
            add,
            import,
        }
    }

    pub fn bind(&self, manager: &Rc<Manager>) {
        for (button, route) in [(&self.add, Route::Add), (&self.import, Route::Import)] {
            let weak = Rc::downgrade(manager);
            button.connect_clicked(move |_| {
                if let Some(manager) = weak.upgrade() {
                    manager.navigate(route.clone());
                }
            });
        }
        self.list.set_filter_func({
            let weak = Rc::downgrade(manager);
            move |row| {
                weak.upgrade()
                    .and_then(|manager| {
                        let entries = manager.entries.borrow();
                        let name = row.widget_name();
                        let index = entries
                            .binary_search_by(|item| item.name.as_str().cmp(name.as_str()))
                            .ok()?;
                        let item = &entries[index];
                        let text = format!(
                            "{} {} {} {}",
                            item.name, item.hostname, item.alias, item.display_user
                        )
                        .to_lowercase();
                        Some(
                            manager
                                .hosts
                                .search
                                .text()
                                .to_lowercase()
                                .split_whitespace()
                                .all(|word| text.contains(word)),
                        )
                    })
                    .unwrap_or(true)
            }
        });
        self.search.connect_search_changed({
            let weak = Rc::downgrade(manager);
            move |_| {
                if let Some(manager) = weak.upgrade() {
                    manager.hosts.list.invalidate_filter();
                    manager.hosts.empty_message();
                }
            }
        });
        self.list.connect_row_selected({
            let weak = Rc::downgrade(manager);
            move |_, row| {
                let (Some(manager), Some(row)) = (weak.upgrade(), row) else {
                    return;
                };
                let name = row.widget_name().to_string();
                let selection = manager.selected.borrow().clone();
                if selection.as_ref() == Some(&name) || manager.hosts.rows.try_borrow().is_err() {
                    return;
                }
                manager.hosts.select(selection.as_deref());
                manager.discard(move |manager| {
                    manager.hosts.reveal(manager, &name);
                    manager.show_selected(false);
                });
            }
        });
    }

    fn empty_message(&self) {
        self.empty
            .set_label(if self.search.text().trim().is_empty() {
                "No saved SSH hosts."
            } else {
                "No matching hosts."
            });
    }

    fn build_row(manager: &Rc<Manager>, item: &HostItem) -> gtk::ListBoxRow {
        let row = gtk::ListBoxRow::builder()
            .activatable(false)
            .focusable(true)
            .build();
        row.set_widget_name(&item.name);
        row.add_css_class("ssh-host");
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        // Keep the gesture's target subtree separate from the menu button.
        // ListBoxRow activation stays disabled so GTK cannot also open a tab.
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        content.set_hexpand(true);
        content.append(&icon("server"));
        let text = gtk::Box::new(gtk::Orientation::Vertical, 1);
        text.set_hexpand(true);
        text.set_valign(gtk::Align::Center);
        let name = ellipsized(&item.name);
        name.add_css_class("ssh-item-title");
        name.set_tooltip_text(Some(&item.name));
        text.append(&name);
        let address = picker::address(item);
        let subtitle = ellipsized(&address);
        subtitle.add_css_class("ssh-muted");
        subtitle.set_tooltip_text(Some(&address));
        text.append(&subtitle);
        content.append(&text);
        let primary = gtk::GestureClick::builder().button(1).build();
        primary.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(manager);
        let target = row.downgrade();
        primary.connect_pressed(move |gesture, presses, _, _| {
            if presses == 1
                && let Some(row) = target.upgrade()
            {
                row.grab_focus();
            }
            if presses == 2
                && let Some(manager) = weak.upgrade()
                && let Some(row) = target.upgrade()
            {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                Self::activate(&manager, &row);
            }
        });
        content.add_controller(primary);
        line.append(&content);
        let menu = gtk::MenuButton::builder()
            .child(&icon("ellipsis"))
            .tooltip_text("Host actions")
            .valign(gtk::Align::Center)
            .build();
        menu.add_css_class("flat");
        menu.add_css_class("ssh-icon-button");
        menu.update_property(&[gtk::accessible::Property::Label("Host actions")]);
        // Build the popover once, on first use, without retaining the manager.
        let weak = Rc::downgrade(manager);
        let host = item.name.clone();
        menu.set_create_popup_func(move |menu| {
            if menu.popover().is_none()
                && let Some(manager) = weak.upgrade()
                && manager.unlocked.get()
            {
                Self::populate_actions(menu, &manager, &host);
            }
        });
        let keyboard = gtk::EventControllerKey::new();
        keyboard.set_propagation_phase(gtk::PropagationPhase::Capture);
        let trigger = menu.downgrade();
        let weak = Rc::downgrade(manager);
        keyboard.connect_key_pressed(move |controller, key, _, mods| {
            use gtk::gdk::{Key, ModifierType};
            if matches!(key, Key::Return | Key::KP_Enter)
                && (mods & gtk::accelerator_get_default_mod_mask()).is_empty()
                && let Some(row) = controller.widget().and_downcast::<gtk::ListBoxRow>()
                && row.is_focus()
                && let Some(manager) = weak.upgrade()
            {
                Self::activate(&manager, &row);
                return glib::Propagation::Stop;
            }
            if (key == Key::Menu || (key == Key::F10 && mods.contains(ModifierType::SHIFT_MASK)))
                && let Some(menu) = trigger.upgrade()
            {
                menu.popup();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        row.add_controller(keyboard);
        line.append(&menu);
        let right_click = gtk::GestureClick::builder().button(3).build();
        right_click.connect_pressed(move |gesture, _, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            menu.popup();
        });
        row.add_controller(right_click);
        row.set_child(Some(&line));
        row
    }

    fn activate(manager: &Rc<Manager>, row: &gtk::ListBoxRow) {
        if !row.is_mapped() || !row.is_selected() || !manager.unlocked.get() {
            return;
        }
        let name = row.widget_name().to_string();
        manager.discard(move |m| m.sessions.open(m, name, None));
    }

    fn populate_actions(menu: &gtk::MenuButton, manager: &Rc<Manager>, host: &str) {
        let actions = action_menu::ActionMenu::new(menu);
        let name = host.to_owned();
        actions.item("Connect", "terminal", manager, move |manager| {
            let name = name.clone();
            manager.discard(move |manager| manager.sessions.open(manager, name, None));
        });
        let name = host.to_owned();
        actions.item(
            "Open in External Terminal",
            "external-link",
            manager,
            move |manager| {
                manager.connect_external(name.clone(), None);
            },
        );
        for (title, glyph, route) in [
            ("Edit", "pencil", Route::Edit(host.to_owned())),
            ("Duplicate", "copy", Route::Duplicate(host.to_owned())),
            ("Delete", "trash-2", Route::Delete(host.to_owned())),
        ] {
            let destructive = matches!(route, Route::Delete(_));
            if destructive {
                actions.separator();
            }
            let button = actions.item(title, glyph, manager, move |manager| {
                manager.navigate(route.clone());
            });
            if destructive {
                button.add_css_class("destructive-action");
            }
        }
    }

    #[cfg(test)]
    pub(super) fn activate_menu_item(&self, host: &str, title: &str) {
        let row = self.rows.borrow()[host].widget.clone();
        let trigger = row
            .child()
            .unwrap()
            .last_child()
            .unwrap()
            .downcast::<gtk::MenuButton>()
            .unwrap();
        trigger.popup();
        let menu = trigger.popover().unwrap();
        assert!(!menu.has_arrow());
        let list = menu.child().unwrap();
        let mut item = list.first_child();
        while let Some(child) = item {
            if let Some(button) = child.downcast_ref::<gtk::Button>()
                && let Some(label) = button
                    .child()
                    .unwrap()
                    .last_child()
                    .and_downcast::<gtk::Label>()
                && label.text() == title
            {
                button.emit_clicked();
                assert!(!menu.is_visible());
                return;
            }
            item = child.next_sibling();
        }
        panic!("Missing host action {title}");
    }

    pub fn sync(&self, manager: &Rc<Manager>) {
        let items = manager.entries.borrow().clone();
        let mut rows = self.rows.borrow_mut();
        rows.retain(|_, row| {
            if items
                .binary_search_by(|item| item.name.cmp(&row.item.name))
                .is_err()
            {
                self.list.remove(&row.widget);
                false
            } else {
                true
            }
        });
        for (index, item) in items.into_iter().enumerate() {
            if rows.get(&item.name).is_some_and(|row| row.item == item) {
                continue;
            }
            if let Some(old) = rows.remove(&item.name) {
                self.list.remove(&old.widget);
            }
            let widget = Self::build_row(manager, &item);
            self.list.insert(&widget, index as i32);
            rows.insert(item.name.clone(), Row { item, widget });
        }
        drop(rows);
        self.list.invalidate_filter();
        self.select(manager.selected.borrow().as_deref());
        self.empty_message();
    }

    fn select(&self, name: Option<&str>) {
        // GTK emits row-selected synchronously. Mark the selected name in the
        // caller before intentional selection, so it cannot start navigation.
        if let Ok(rows) = self.rows.try_borrow_mut() {
            let row = name.and_then(|name| rows.get(name)).map(|row| &row.widget);
            if self.list.selected_row().as_ref() != row {
                self.list.select_row(row);
            }
        }
        self.empty_message();
    }

    pub fn reveal(&self, manager: &Manager, name: &str) {
        manager.selected.replace(Some(name.into()));
        let hidden = self
            .rows
            .borrow()
            .get(name)
            .is_some_and(|row| !row.widget.is_child_visible());
        if hidden {
            self.search.set_text("");
            self.list.invalidate_filter();
        }
        self.select(Some(name));
        if let Some(row) = self.rows.borrow().get(name) {
            let row = row.widget.downgrade();
            glib::idle_add_local_once(move || {
                if let Some(row) = row.upgrade()
                    && let Some(scroll) = row
                        .ancestor(gtk::ScrolledWindow::static_type())
                        .and_downcast::<gtk::ScrolledWindow>()
                    && let Some(list) = row.parent()
                    && let Some(point) = row.compute_point(&list, &gtk::graphene::Point::zero())
                {
                    let adjust = scroll.vadjustment();
                    adjust.clamp_page(
                        f64::from(point.y()),
                        f64::from(point.y()) + f64::from(row.height()),
                    );
                }
            });
        }
    }
}

impl Manager {
    pub fn delete(self: &Rc<Self>, name: String) {
        if !self.entries.borrow().iter().any(|host| host.name == name) {
            self.message("SSH host not found");
            return;
        }
        self.confirm(
            &format!("Delete “{name}”?"),
            Confirmation::DeleteHost,
            move |manager| {
                manager.manage(
                    Request::DeleteHost { name: name.clone() },
                    move |manager, result| {
                        if result.is_ok() {
                            manager.show_selected(false);
                        }
                    },
                );
            },
        );
    }

    pub fn import_config(self: &Rc<Self>) {
        self.choose_file("Import hosts from OpenSSH config", false, |this, path| {
            this.operation(
                move |backend| {
                    let mut imported = BTreeMap::<String, Host>::new();
                    if !path.is_file() {
                        return Err(window::Problem::Error(
                            "Choose an OpenSSH configuration file".into(),
                        ));
                    }
                    configured(
                        &path,
                        &home()?,
                        &mut imported,
                        &mut vec![],
                        &mut vec![],
                        &mut ConfigWatch::default(),
                    );
                    let existing = visible(backend.index()?)?;
                    let mut next = backend.index()?.clone();
                    let mut count = 0;
                    for (name, mut host) in imported {
                        if existing.contains_key(&name) || !valid_destination(&name) {
                            continue;
                        }
                        if host.hostname.is_empty() {
                            host.hostname = host.alias.clone();
                        }
                        if !valid_hostname(&host.hostname)
                            || (!host.user.is_empty() && !valid_username(&host.user))
                        {
                            continue;
                        }
                        next.hidden.remove(&name);
                        next.hosts.insert(name, host);
                        count += 1;
                    }
                    if count == 0 {
                        return Err(window::Problem::Error(
                            "No new named hosts found in this configuration".into(),
                        ));
                    }
                    backend.commit(next)?;
                    Ok(backend.state(false)?)
                },
                |this, result| {
                    if result.is_ok() {
                        this.message("");
                    }
                },
            );
        });
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires a Wayland session and an isolated SSH Manager test home"]
fn host_activation_is_exclusive_to_the_row() {
    use crate::workflows::ssh::Auth;
    use std::time::Duration;
    let fixture = std::env::var("ARCH_SSH_GUI_FIXTURE").unwrap();
    assert_eq!(std::env::var("HOME").unwrap(), fixture);
    gtk::init().unwrap();
    let app = gtk::Application::new(None::<&str>, gio::ApplicationFlags::NON_UNIQUE);
    app.register(gio::Cancellable::NONE).unwrap();
    glib::MainContext::default().block_on(async {
        let manager = Manager::new(&app, Route::Hosts);
        manager.present(false);
        for _ in 0..250 {
            if !manager.is_busy() {
                break;
            }
            glib::timeout_future(Duration::from_millis(20)).await;
        }
        manager.unlock_screen.password.set_text("fixture-master");
        manager
            .unlock_screen
            .confirmation
            .set_text("fixture-master");
        manager
            .unlock_screen
            .password
            .emit_by_name::<()>("activate", &[]);
        for _ in 0..250 {
            if manager.unlocked.get() {
                break;
            }
            glib::timeout_future(Duration::from_millis(20)).await;
        }
        assert!(manager.unlocked.get());
        // Presentation fixtures only. Neither name exists in the SSH backend.
        manager.entries.replace(
            ["Alpha", "Beta"]
                .into_iter()
                .map(|host| HostItem {
                    name: host.into(),
                    alias: String::new(),
                    hostname: "example.test".into(),
                    user: String::new(),
                    display_user: "fixture".into(),
                    port: None,
                    auth: Auth::Key,
                    has_credential: false,
                    identity_file: String::new(),
                    managed: false,
                })
                .collect(),
        );
        let hosts = &manager.hosts;
        hosts.sync(&manager);
        for index in [0, 1, 0, 1] {
            hosts
                .list
                .select_row(hosts.list.row_at_index(index).as_ref());
        }
        let row = hosts.list.selected_row().unwrap();
        assert_eq!(row.widget_name(), "Beta");
        assert_eq!(manager.selected.borrow().as_deref(), Some("Beta"));
        let content = row.child().unwrap().first_child().unwrap();
        let gesture = content
            .observe_controllers()
            .iter::<glib::Object>()
            .flatten()
            .find_map(|c| c.downcast::<gtk::GestureClick>().ok())
            .unwrap();
        let press = |count: i32| gesture.emit_by_name::<()>("pressed", &[&count, &8f64, &8f64]);
        press(1);
        assert_eq!(manager.sessions.created(), 0);
        press(2);
        press(3);
        press(2); // Already unmapped. A stale event cannot open another tab.
        assert_eq!(manager.sessions.created(), 1);
        assert_eq!(
            manager.stack.visible_child_name().as_deref(),
            Some("sessions")
        );
        assert!(
            gtk::prelude::GtkWindowExt::focus(&manager.window)
                .unwrap()
                .is::<vte4::Terminal>()
        );
        manager.page("hosts");
        row.grab_focus();
        let keyboard = row
            .observe_controllers()
            .iter::<glib::Object>()
            .flatten()
            .find_map(|c| c.downcast::<gtk::EventControllerKey>().ok())
            .unwrap();
        let enter = || {
            keyboard.emit_by_name::<bool>(
                "key-pressed",
                &[
                    &gtk::gdk::Key::Return,
                    &0u32,
                    &gtk::gdk::ModifierType::empty(),
                ],
            )
        };
        assert!(row.is_focus());
        assert!(enter());
        assert_eq!(manager.sessions.created(), 2);
        assert!(!enter());
        manager.lock();
        press(2);
        assert_eq!(manager.sessions.created(), 2);
        manager.window.destroy();
    });
}
