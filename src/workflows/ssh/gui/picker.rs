//! The two New Session triggers share one authorized presentation model.
//! GTK recycles visible rows instead of allocating widgets for every host.
use super::{window::Manager, *};
use crate::workflows::ssh::ui::HostItem;
use std::cell::{Cell, RefCell};

struct Choice {
    name: String,
    address: String,
    keywords: String,
}

pub(super) fn address(host: &HostItem) -> String {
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

#[derive(Default)]
pub(super) struct Picker {
    model: RefCell<Option<gio::ListStore>>,
}

impl Picker {
    pub fn sync(&self, hosts: &[HostItem]) {
        let Some(model) = self.model.borrow().clone() else {
            return;
        };
        let choices = hosts
            .iter()
            .map(|host| {
                let address = address(host);
                let keywords = format!("{} {} {}", host.name, host.alias, address).to_lowercase();
                glib::BoxedAnyObject::new(Choice {
                    name: host.name.clone(),
                    address,
                    keywords,
                })
            })
            .collect::<Vec<_>>();
        model.splice(0, model.n_items(), &choices);
    }

    pub fn clear(&self) {
        if let Some(model) = self.model.take() {
            model.remove_all();
        }
    }

    pub fn attach(&self, m: &Rc<Manager>, trigger: &gtk::MenuButton) {
        if self.model.borrow().is_none() {
            self.model
                .replace(Some(gio::ListStore::new::<glib::BoxedAnyObject>()));
            self.sync(&m.entries.borrow());
        }
        let model = self.model.borrow().as_ref().unwrap().clone();
        let pop = action_menu::popup(trigger, "ssh-picker");
        if trigger.has_css_class("ssh-empty-session") {
            pop.set_halign(gtk::Align::Center);
        }
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        header.add_css_class("ssh-picker-header");
        header.append(&outline("search", 18));
        let search = gtk::Entry::builder()
            .placeholder_text("Search hosts")
            .has_frame(false)
            .hexpand(true)
            .build();
        search.update_property(&[gtk::accessible::Property::Label("Search hosts")]);
        header.append(&search);
        body.append(&header);
        body.append(&gtk::Separator::new(gtk::Orientation::Horizontal));

        let filter = gtk::CustomFilter::new(|_| true);
        let filtered = gtk::FilterListModel::new(Some(model.clone()), Some(filter.clone()));
        let selection = gtk::SingleSelection::new(Some(filtered.clone()));
        let list = gtk::ListView::new(Some(selection.clone()), Some(rows()));
        list.set_single_click_activate(true);
        list.set_show_separators(false);
        let scroll = scrolled(&list);
        scroll.set_vexpand(false);
        // Reserve the unfiltered viewport so a search never moves the anchor.
        let height = |n: u32| 44 * n.clamp(1, 5) as i32 + 10;
        scroll.set_min_content_height(height(model.n_items()));
        let viewport = scroll.downgrade();
        model.connect_items_changed(move |model, _, _, _| {
            if let Some(scroll) = viewport.upgrade() {
                scroll.set_min_content_height(height(model.n_items()));
            }
        });
        let empty = muted("No matching hosts");
        empty.set_halign(gtk::Align::Center);
        empty.set_can_target(false);
        empty.set_visible(selection.n_items() == 0);
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&scroll));
        overlay.add_overlay(&empty);
        body.append(&overlay);
        body.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        footer.add_css_class("ssh-picker-footer");
        for hint in ["↑ ↓  Navigate", "↵  Connect", "Esc  Close"] {
            let hint = label(hint);
            hint.set_hexpand(true);
            footer.append(&hint);
        }
        body.append(&footer);
        pop.set_child(Some(&body));

        let weak = Rc::downgrade(m);
        let menu = pop.downgrade();
        // One selection per presentation, including during the popdown transition.
        let committed = Rc::new(Cell::new(false));
        let picked = committed.clone();
        list.connect_activate(move |view, pos| {
            let Some(pop) = menu.upgrade().filter(|p| p.is_mapped() && !picked.get()) else {
                return;
            };
            let Some(m) = weak.upgrade().filter(|m| m.unlocked.get()) else {
                return;
            };
            let Some(item) = view
                .model()
                .and_then(|model| model.item(pos))
                .and_downcast::<glib::BoxedAnyObject>()
            else {
                return;
            };
            let name = item.borrow::<Choice>().name.clone();
            picked.set(true);
            pop.popdown();
            m.sessions.open(&m, name, None);
        });

        let visible = empty.downgrade();
        filtered.connect_items_changed(move |model, _, _, _| {
            if let Some(message) = visible.upgrade() {
                message.set_visible(model.n_items() == 0);
            }
        });
        let view = list.downgrade();
        let selected = selection.clone();
        search.connect_changed(move |entry| {
            let query = entry.text().trim().to_lowercase();
            filter.set_filter_func(move |item| {
                item.downcast_ref::<glib::BoxedAnyObject>()
                    .unwrap()
                    .borrow::<Choice>()
                    .keywords
                    .contains(&query)
            });
            if let Some(list) = view.upgrade() {
                select(&list, &selected, 0);
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let menu = pop.downgrade();
        let view = list.downgrade();
        let selected = selection.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            use gtk::gdk::Key;
            let Some(list) = view.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let index = selected.selected();
            match key {
                Key::Escape => {
                    if let Some(menu) = menu.upgrade() {
                        menu.popdown()
                    }
                }
                Key::Down | Key::Up => {
                    let next = if key == Key::Up {
                        index.saturating_sub(1)
                    } else {
                        index.saturating_add(1)
                    };
                    select(&list, &selected, next);
                }
                Key::Return | Key::KP_Enter => {
                    if index < selected.n_items() {
                        list.emit_by_name::<()>("activate", &[&index]);
                    }
                }
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        pop.add_controller(keys);
        let target = list.downgrade();
        let selected = selection.clone();
        search.connect_activate(move |_| {
            if let Some(list) = target.upgrade()
                && selected.selected() < selected.n_items()
            {
                list.emit_by_name::<()>("activate", &[&selected.selected()]);
            }
        });
        let entry = search.clone();
        pop.connect_map(move |_| {
            committed.set(false);
            search.grab_focus();
        });
        pop.connect_closed(move |_| {
            entry.set_text("");
            select(&list, &selection, 0);
        });
    }
}

fn select(list: &gtk::ListView, selection: &gtk::SingleSelection, pos: u32) {
    if pos < selection.n_items() {
        selection.set_selected(pos);
        list.scroll_to(pos, gtk::ListScrollFlags::empty(), None);
    }
}

fn rows() -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().unwrap();
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 9);
        line.append(&outline("server", 18));
        let info = gtk::Box::new(gtk::Orientation::Vertical, 1);
        info.set_valign(gtk::Align::Center);
        info.set_hexpand(true);
        let name = ellipsized("");
        name.add_css_class("ssh-item-title");
        let address = ellipsized("");
        address.add_css_class("ssh-muted");
        for field in [&name, &address] {
            field.set_single_line_mode(true);
            info.append(field);
        }
        item.connect_item_notify(move |item| {
            if let Some(data) = item.item().and_downcast::<glib::BoxedAnyObject>() {
                let choice = data.borrow::<Choice>();
                name.set_label(&choice.name);
                address.set_label(&choice.address);
            } else {
                name.set_label("");
                address.set_label("");
            }
        });
        line.append(&info);
        let terminal = outline("terminal", 18);
        terminal.add_css_class("ssh-muted");
        line.append(&terminal);
        item.set_child(Some(&line));
    });
    factory
}
