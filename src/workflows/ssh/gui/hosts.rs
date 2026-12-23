use super::segments::DIVIDER;
use super::{window::Manager, *};
use crate::workflows::ssh::ui::{HostItem, Request};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
};

const INSPECTOR: i32 = 348;
const MIN_INSPECTOR: i32 = 280;
const MAX_INSPECTOR: i32 = 420;
// A split workspace must still fit a host tile alongside a resized inspector.
const COMPACT: i32 = MAX_INSPECTOR + DIVIDER + 288;
fn address(host: &HostItem) -> String {
    let addr = if host.hostname.is_empty() {
        &host.alias
    } else {
        &host.hostname
    };
    if host.display_user.is_empty() {
        addr.clone()
    } else {
        format!("{}@{addr}", host.display_user)
    }
}

struct Row {
    item: HostItem,
    widget: gtk::FlowBoxChild,
    captions: gtk::Box,
    keywords: String,
}

pub(super) struct Hosts {
    pub root: gtk::Overlay,
    split: gtk::Paned,
    overlay: Cell<bool>,
    pub details: gtk::Box,
    pub search: gtk::SearchEntry,
    list: gtk::FlowBox,
    empty: gtk::Label,
    count: gtk::Label,
    rows: RefCell<BTreeMap<String, Row>>,
    add: gtk::Button,
    import: gtk::Button,
    pub(super) terminal: gtk::Button,
    grid: gtk::ToggleButton,
    lines: gtk::ToggleButton,
    sort: gtk::ToggleButton,
}

fn toggle(glyph: &'static str, title: &str) -> gtk::ToggleButton {
    let b = gtk::ToggleButton::builder()
        .child(&icon(glyph))
        .tooltip_text(title)
        .build();
    b.add_css_class("flat");
    b.add_css_class("ssh-icon-button");
    b.update_property(&[gtk::accessible::Property::Label(title)]);
    b
}

impl Hosts {
    pub fn new(list_view: bool) -> Self {
        let root = gtk::Overlay::new();
        let split = gtk::Paned::builder()
            .orientation(gtk::Orientation::Horizontal)
            .resize_start_child(true)
            .resize_end_child(false)
            .shrink_start_child(false)
            .shrink_end_child(false)
            .build();
        root.set_child(Some(&split));
        // The first unlock may precede the paned widget's first allocation.
        let initial = Cell::new(true);
        split.connect_max_position_notify(move |pane| {
            if pane.end_child().is_some_and(|w| w.is_visible())
                && pane.width() > 0
                && initial.replace(false)
            {
                pane.set_position(pane.width() - INSPECTOR - DIVIDER);
            }
        });
        split.connect_position_notify(|pane| {
            if pane.end_child().is_some_and(|w| w.is_visible()) && pane.width() > 0 {
                let min = (pane.width() - MAX_INSPECTOR - DIVIDER).max(pane.min_position());
                let max = pane.max_position();
                if min <= max && pane.position() < min {
                    pane.set_position(min);
                }
            }
        });
        let panel = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let header = gtk::Box::new(gtk::Orientation::Vertical, 0);
        header.add_css_class("ssh-workspace-header");
        let search = gtk::SearchEntry::builder()
            .placeholder_text("Find a host or SSH user@hostname…")
            .build();
        search.set_search_delay(0);
        search.update_property(&[gtk::accessible::Property::Label("Search hosts")]);
        header.append(&search);
        panel.append(&header);
        panel.append(&section_separator());
        let toolbar = segments::bar();
        let add = gtk::Button::new();
        set_action_caption(&add, "plus", "New Host");
        let terminal = gtk::Button::new();
        set_action_caption(&terminal, "terminal", "New Terminal");
        let import = icon_button("file-input", "Import SSH configuration or backup");
        segments::leading(&toolbar, &add);
        segments::leading(&toolbar, &terminal);
        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        toolbar.append(&spacer);
        let sort = toggle("arrow-down-up", "Sort by name descending");
        let grid = toggle("layout-grid", "Grid view");
        let lines = toggle("list", "List view");
        lines.set_group(Some(&grid));
        for b in [&sort, &grid, &lines] {
            segments::trailing(&toolbar, b);
        }
        panel.append(&toolbar);
        panel.append(&section_separator());
        let list = gtk::FlowBox::builder()
            .homogeneous(true)
            .column_spacing(8)
            .row_spacing(8)
            .min_children_per_line(1)
            .max_children_per_line(128)
            .valign(gtk::Align::Start)
            .selection_mode(gtk::SelectionMode::Single)
            .activate_on_single_click(false)
            .build();
        list.add_css_class("ssh-host-list");
        let empty = muted("No saved SSH hosts.");
        empty.add_css_class("ssh-workspace-empty");
        let results = gtk::Box::new(gtk::Orientation::Vertical, 0);
        results.append(&empty);
        results.append(&list);
        panel.append(&scrolled(&results));
        panel.append(&section_separator());
        let footer = segments::footer();
        footer.add_css_class("ssh-workspace-footer");
        let count = muted("");
        count.set_hexpand(true);
        footer.append(&count);
        segments::trailing(&footer, &import);
        panel.append(&footer);
        split.set_start_child(Some(&panel));
        let details = gtk::Box::new(gtk::Orientation::Vertical, 0);
        details.add_css_class("ssh-inspector");
        details.set_visible(false);
        split.set_end_child(Some(&details));
        let hosts = Self {
            root,
            split,
            overlay: Cell::new(false),
            details,
            search,
            list,
            empty,
            count,
            rows: Default::default(),
            add,
            import,
            terminal,
            grid,
            lines,
            sort,
        };
        hosts.set_view(list_view);
        hosts
    }

    pub fn resize(&self, width: i32) {
        let overlay = width < COMPACT;
        self.fit_toolbar(if !overlay && self.details.is_visible() {
            width - MAX_INSPECTOR - DIVIDER
        } else {
            width
        });
        if self.overlay.replace(overlay) != overlay {
            if overlay {
                self.split.set_end_child(gtk::Widget::NONE);
                self.details.set_halign(gtk::Align::End);
                self.details.add_css_class("floating");
                self.root.add_overlay(&self.details);
            } else {
                self.root.remove_overlay(&self.details);
                self.details.set_halign(gtk::Align::Fill);
                self.details.remove_css_class("floating");
                self.split.set_end_child(Some(&self.details));
                self.split.set_position(width - INSPECTOR - DIVIDER);
            }
        }
        if overlay {
            self.details.set_width_request(INSPECTOR.min(width));
        } else {
            self.details.set_width_request(MIN_INSPECTOR);
        }
    }

    fn fit_toolbar(&self, available: i32) {
        let compact = available < 400;
        for button in [&self.add, &self.terminal] {
            if let Some(label) = button
                .child()
                .and_then(|row| row.last_child())
                .and_downcast::<gtk::Label>()
            {
                label.set_visible(!compact);
                button.set_tooltip_text(compact.then_some(label.text().as_str()));
            }
        }
    }

    pub fn show_details(&self, visible: bool) {
        let show = visible && self.details.first_child().is_some();
        if show && !self.details.is_visible() && !self.overlay.get() {
            let width = self.split.width();
            if width > 0 {
                self.split.set_position(width - INSPECTOR - DIVIDER);
            }
        }
        if self.split.width() > 0 {
            self.fit_toolbar(if show && !self.overlay.get() {
                self.split.width() - MAX_INSPECTOR - DIVIDER
            } else {
                self.split.width()
            });
        }
        self.details.set_visible(show);
    }

    fn format(captions: &gtk::Box, list: bool) {
        captions.set_orientation(if list {
            gtk::Orientation::Horizontal
        } else {
            gtk::Orientation::Vertical
        });
        captions.set_homogeneous(list);
        captions.set_spacing(if list { 12 } else { 2 });
    }

    fn set_view(&self, list: bool) {
        if list {
            self.lines.set_active(true);
            self.list.add_css_class("lines");
        } else {
            self.grid.set_active(true);
            self.list.remove_css_class("lines");
        }
        self.list
            .set_max_children_per_line(if list { 1 } else { 128 });
        self.list.set_row_spacing(if list { 4 } else { 8 });
        for row in self.rows.borrow().values() {
            Self::format(&row.captions, list);
        }
    }

    pub fn bind(&self, manager: &Rc<Manager>) {
        for (button, route) in [(&self.add, Route::Add), (&self.import, Route::Import)] {
            let weak = Rc::downgrade(manager);
            button.connect_clicked(move |_| {
                if let Some(m) = weak.upgrade() {
                    m.navigate(route.clone())
                }
            });
        }
        let weak = Rc::downgrade(manager);
        self.terminal.connect_clicked(move |_| {
            if let Some(m) = weak.upgrade() {
                m.sessions.new_terminal(&m)
            }
        });
        for (button, list) in [(&self.lines, true), (&self.grid, false)] {
            let weak = Rc::downgrade(manager);
            button.connect_toggled(move |button| {
                if button.is_active()
                    && let Some(m) = weak.upgrade()
                {
                    m.hosts.set_view(list);
                    workspace::Preferences { list }.save();
                }
            });
        }
        let weak = Rc::downgrade(manager);
        self.sort.connect_toggled(move |b| {
            if let Some(m) = weak.upgrade() {
                let descending = b.is_active();
                b.set_tooltip_text(Some(if descending {
                    "Sort by name ascending"
                } else {
                    "Sort by name descending"
                }));
                m.hosts.list.set_sort_func(move |a, b| {
                    let order = a.widget_name().cmp(&b.widget_name());
                    match if descending { order.reverse() } else { order } {
                        std::cmp::Ordering::Less => gtk::Ordering::Smaller,
                        std::cmp::Ordering::Greater => gtk::Ordering::Larger,
                        _ => gtk::Ordering::Equal,
                    }
                });
            }
        });
        let weak = Rc::downgrade(manager);
        self.search.connect_changed(move |_| {
            if let Some(m) = weak.upgrade() {
                m.hosts.filter()
            }
        });
        // Opening the inspector can put another tile (or the overlay) under
        // the pointer. Keep both presses on the original host across reflow.
        let primary = gtk::GestureClick::builder().button(1).build();
        primary.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(manager);
        let target = glib::WeakRef::<gtk::FlowBoxChild>::new();
        primary.connect_pressed(move |gesture, presses, x, y| {
            let Some(m) = weak.upgrade() else { return };
            if presses == 1 {
                target.set(None);
                let Some(hit) = m.hosts.root.pick(x, y, gtk::PickFlags::DEFAULT) else {
                    return;
                };
                if hit.is::<gtk::MenuButton>()
                    || hit.ancestor(gtk::MenuButton::static_type()).is_some()
                {
                    return;
                }
                let Some(row) = hit
                    .clone()
                    .downcast::<gtk::FlowBoxChild>()
                    .ok()
                    .or_else(|| {
                        hit.ancestor(gtk::FlowBoxChild::static_type())
                            .and_downcast()
                    })
                else {
                    return;
                };
                if row.parent().as_ref() != Some(m.hosts.list.upcast_ref()) {
                    return;
                }
                gesture.set_state(gtk::EventSequenceState::Claimed);
                target.set(Some(&row));
                row.grab_focus();
                if row.is_selected() {
                    if !m
                        .form
                        .borrow()
                        .as_ref()
                        .is_some_and(|f| f.editing(&row.widget_name()))
                    {
                        m.discard(|m| m.show_selected(false));
                    }
                } else {
                    m.hosts.list.select_child(&row);
                }
            } else if presses == 2
                && let Some(row) = target.upgrade()
            {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                Self::activate(&m, &row);
            }
        });
        self.root.add_controller(primary);
        let weak = Rc::downgrade(manager);
        self.list.connect_selected_children_changed(move |list| {
            let Some(m) = weak.upgrade() else { return };
            if m.hosts.rows.try_borrow().is_err() {
                return;
            }
            let Some(row) = list.selected_children().pop() else {
                return;
            };
            let name = row.widget_name().to_string();
            let selection = m.selected.borrow().clone();
            if selection.as_ref() == Some(&name) {
                return;
            }
            if m.has_draft() {
                m.hosts.select(selection.as_deref());
            }
            m.discard(move |m| {
                m.hosts.reveal(m, &name);
                m.show_selected(false);
            });
        });
    }

    fn filter(&self) {
        let query = self.search.text().to_lowercase();
        let rows = self.rows.borrow();
        let mut count = 0;
        for row in rows.values() {
            let matches = query
                .split_whitespace()
                .all(|term| row.keywords.contains(term));
            row.widget.set_visible(matches);
            count += usize::from(matches);
        }
        let total = rows.len();
        let suffix = if total == 1 { "host" } else { "hosts" };
        self.count.set_label(&if count == total {
            format!("{total} {suffix}")
        } else {
            format!("{count} of {total} {suffix}")
        });
        self.empty.set_label(if total == 0 {
            "No saved SSH hosts. Choose New Host or import a configuration."
        } else {
            "No matching hosts."
        });
        self.empty.set_visible(count == 0);
        self.list.set_visible(count > 0);
    }
    fn build_row(manager: &Rc<Manager>, item: &HostItem) -> Row {
        let row = gtk::FlowBoxChild::builder().focusable(true).build();
        row.set_widget_name(&item.name);
        row.add_css_class("ssh-host");
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.set_overflow(gtk::Overflow::Hidden);
        let server = outline("server", 18);
        server.set_margin_start(10);
        line.append(&server);
        let text = gtk::Box::new(gtk::Orientation::Vertical, 1);
        text.set_hexpand(true);
        text.set_valign(gtk::Align::Center);
        let name = ellipsized(&item.name);
        name.add_css_class("ssh-item-title");
        name.set_tooltip_text(Some(&item.name));
        text.append(&name);
        let address = address(item);
        let subtitle = ellipsized(&address);
        subtitle.add_css_class("ssh-muted");
        subtitle.set_tooltip_text(Some(&address));
        text.append(&subtitle);
        for l in [&name, &subtitle] {
            l.set_max_width_chars(1);
            l.set_hexpand(true);
        }
        Self::format(&text, manager.hosts.lines.is_active());
        line.append(&text);
        let menu = Self::actions(manager, &item.name);
        let keyboard = gtk::EventControllerKey::new();
        keyboard.set_propagation_phase(gtk::PropagationPhase::Capture);
        let trigger = menu.downgrade();
        let weak = Rc::downgrade(manager);
        keyboard.connect_key_pressed(move |controller, key, _, mods| {
            use gtk::gdk::{Key, ModifierType};
            if matches!(key, Key::Return | Key::KP_Enter)
                && (mods & gtk::accelerator_get_default_mod_mask()).is_empty()
                && let Some(row) = controller.widget().and_downcast::<gtk::FlowBoxChild>()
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
        // GTK also marks ancestors hovered when the pointer is over a child.
        let motion = gtk::EventControllerMotion::new();
        let tile = row.downgrade();
        motion.connect_contains_pointer_notify(move |motion| {
            if let Some(tile) = tile.upgrade() {
                if motion.contains_pointer() {
                    tile.add_css_class("action-hover");
                } else {
                    tile.remove_css_class("action-hover");
                }
            }
        });
        menu.add_controller(motion);
        segments::trailing(&line, &menu);
        let right_click = gtk::GestureClick::builder().button(3).build();
        right_click.connect_pressed(move |gesture, _, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            menu.popup();
        });
        row.add_controller(right_click);
        row.set_child(Some(&line));
        let keywords = format!(
            "{} {} {} {} {}",
            item.name, item.hostname, item.alias, item.user, address
        )
        .to_lowercase();
        Row {
            widget: row,
            item: item.clone(),
            captions: text,
            keywords,
        }
    }

    pub fn actions(manager: &Rc<Manager>, name: &str) -> gtk::MenuButton {
        let menu = gtk::MenuButton::builder()
            .child(&icon("ellipsis"))
            .tooltip_text("Host actions")
            .build();
        menu.add_css_class("flat");
        menu.add_css_class("ssh-icon-button");
        menu.update_property(&[gtk::accessible::Property::Label("Host actions")]);
        // Build the popover once, on first use, without retaining the manager.
        let weak = Rc::downgrade(manager);
        let host = name.to_owned();
        menu.set_create_popup_func(move |menu| {
            if menu.popover().is_none()
                && let Some(manager) = weak.upgrade()
                && manager.unlocked.get()
            {
                Self::populate_actions(menu, &manager, &host);
            }
        });
        menu
    }

    fn activate(manager: &Rc<Manager>, row: &gtk::FlowBoxChild) {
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
            let row = Self::build_row(manager, &item);
            self.list.insert(&row.widget, index as i32);
            rows.insert(item.name.clone(), row);
        }
        drop(rows);
        self.filter();
        self.select(manager.selected.borrow().as_deref());
    }

    pub(super) fn select(&self, name: Option<&str>) {
        // Selection signals are synchronous. Keep programmatic changes out of navigation.
        if let Ok(rows) = self.rows.try_borrow_mut() {
            if let Some(row) = name.and_then(|n| rows.get(n)) {
                if !row.widget.is_selected() {
                    self.list.select_child(&row.widget);
                }
            } else {
                self.list.unselect_all();
            }
        }
    }

    pub fn reveal(&self, manager: &Manager, name: &str) {
        manager.selected.replace(Some(name.into()));
        let hidden = self
            .rows
            .borrow()
            .get(name)
            .is_some_and(|row| !row.widget.is_visible());
        if hidden {
            self.search.set_text("");
            self.filter();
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
        for _ in 0..1500 {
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
        for _ in 0..1500 {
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
        assert_eq!(hosts.count.text(), "2 hosts");
        assert!(hosts.list.selected_children().is_empty());
        assert!(!hosts.details.is_visible());
        for index in [0, 1, 0, 1] {
            hosts
                .list
                .select_child(&hosts.list.child_at_index(index).unwrap());
        }
        let row = hosts.list.selected_children().pop().unwrap();
        assert_eq!(row.widget_name(), "Beta");
        assert_eq!(manager.selected.borrow().as_deref(), Some("Beta"));
        hosts.search.set_text("alpha FIXTURE@example.test");
        assert_eq!(hosts.count.text(), "1 of 2 hosts");
        hosts.search.set_text("no-match");
        assert!(hosts.empty.is_visible());
        hosts.search.set_text("");
        assert_eq!(hosts.count.text(), "2 hosts");
        hosts.lines.emit_clicked();
        assert!(workspace::Preferences::load().list);
        assert_eq!(hosts.list.max_children_per_line(), 1);
        hosts.grid.emit_clicked();
        assert!(!workspace::Preferences::load().list);
        hosts.sort.emit_clicked();
        assert_eq!(hosts.list.child_at_index(0).unwrap(), row);
        hosts.sort.emit_clicked();
        assert!(row.is_selected());
        assert!(hosts.details.is_visible());
        let header = hosts.details.first_child().unwrap().first_child().unwrap();
        let title = header.first_child().and_downcast::<gtk::Label>().unwrap();
        assert_eq!(title.text(), "Beta");
        let close = header.last_child().and_downcast::<gtk::Button>().unwrap();
        close.emit_clicked();
        assert!(!hosts.details.is_visible());
        assert!(manager.selected.borrow().is_none());
        assert!(hosts.list.selected_children().is_empty());
        assert!(manager.form.borrow().is_none());
        hosts.resize(600);
        assert_eq!(
            hosts.details.parent().as_ref(),
            Some(hosts.root.upcast_ref())
        );
        hosts.resize(1100);
        assert_eq!(
            hosts.details.parent().as_ref(),
            Some(hosts.split.upcast_ref())
        );
        // Wait for GTK to allocate the full-width grid before hit testing.
        let panel = hosts.split.start_child().unwrap();
        for _ in 0..150 {
            if row.is_mapped() && row.width() > 0 && panel.width() == hosts.split.width() {
                break;
            }
            glib::timeout_future(Duration::from_millis(20)).await;
        }
        assert!(row.is_mapped() && row.width() > 0);
        assert_eq!(panel.width(), hosts.split.width());
        let bounds = row.compute_bounds(&hosts.root).unwrap();
        let gesture = hosts
            .root
            .observe_controllers()
            .iter::<glib::Object>()
            .flatten()
            .find_map(|c| c.downcast::<gtk::GestureClick>().ok())
            .unwrap();
        let press = |count: i32| {
            gesture.emit_by_name::<()>(
                "pressed",
                &[
                    &count,
                    &(bounds.x() as f64 + 18.),
                    &(bounds.y() as f64 + 18.),
                ],
            )
        };
        press(1);
        assert!(hosts.details.is_visible());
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
