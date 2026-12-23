//! Window chrome and non-sensitive presentation preferences.
use super::{window::Manager, *};
use crate::workflows::runtime;
use std::collections::BTreeMap;

#[derive(Default, Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct Preferences {
    pub list: bool,
}

impl Preferences {
    pub fn load() -> Self {
        runtime::state()
            .ok()
            .and_then(|dir| {
                serde_json::from_str(&runtime::text(dir.join("ssh-workspace.json"))).ok()
            })
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let Ok(dir) = runtime::state()
            && let Err(error) = runtime::save(
                dir.join("ssh-workspace.json"),
                serde_json::to_vec(self).unwrap(),
            )
        {
            eprintln!("Could not save SSH workspace preferences: {error}");
        }
    }
}

pub(super) struct Chrome {
    pub sidebar: gtk::Box,
    pub title: gtk::WindowHandle,
    bar: gtk::Box,
    pub(super) vault: gtk::Button,
    locked: gtk::Label,
    nav: BTreeMap<&'static str, gtk::Button>,
    lock: gtk::Button,
}

fn navigation_button(glyph: &'static str, title: &str) -> gtk::Button {
    let button = icon_button(glyph, title);
    button.add_css_class("ssh-segment");
    button.add_css_class("ssh-nav");
    button
}

impl Chrome {
    pub fn new(sessions: &sessions::Sessions) -> Self {
        let sidebar = gtk::Box::new(gtk::Orientation::Vertical, 0);
        sidebar.add_css_class("ssh-sidebar");
        let group = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let mut nav = BTreeMap::new();
        for (page, title, glyph) in [
            ("hosts", "Hosts", "server"),
            ("keys", "Keychain", "key-round"),
            ("settings", "Settings", "settings"),
            ("help", "Help", "circle-help"),
        ] {
            let button = navigation_button(glyph, title);
            group.append(&button);
            group.append(&section_separator());
            nav.insert(page, button);
        }
        group.set_vexpand(true);
        sidebar.append(&group);
        sidebar.append(&section_separator());
        let lock = navigation_button("lock-keyhole", "Lock vault");
        sidebar.append(&lock);

        let title = gtk::WindowHandle::new();
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        row.add_css_class("ssh-titlebar");
        row.append(&gtk::WindowControls::new(gtk::PackType::Start));
        let locked = label("SSH Manager");
        locked.set_xalign(0.5);
        locked.set_hexpand(true);
        row.append(&locked);
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        bar.set_hexpand(true);
        bar.set_visible(false);
        let vault = gtk::Button::builder()
            .child(&action_caption("vault", "Local Vault"))
            .build();
        vault.add_css_class("ssh-tab");
        vault.add_css_class("ssh-vault-tab");
        bar.append(&vault);
        bar.append(&sessions.strip);
        row.append(&bar);
        row.append(&gtk::WindowControls::new(gtk::PackType::End));
        title.set_child(Some(&row));
        Self {
            sidebar,
            title,
            bar,
            vault,
            locked,
            nav,
            lock,
        }
    }

    pub fn bind(&self, m: &Rc<Manager>) {
        let weak = Rc::downgrade(m);
        self.vault.connect_clicked(move |_| {
            if let Some(m) = weak.upgrade() {
                m.navigate(Route::Hosts);
            }
        });
        for (page, button) in &self.nav {
            let route = match *page {
                "keys" => Route::Keys,
                "settings" => Route::Settings,
                "help" => Route::Help,
                _ => Route::Hosts,
            };
            let weak = Rc::downgrade(m);
            button.connect_clicked(move |_| {
                if let Some(m) = weak.upgrade() {
                    m.navigate(route.clone())
                }
            });
        }
        let weak = Rc::downgrade(m);
        self.lock.connect_clicked(move |_| {
            if let Some(m) = weak.upgrade() {
                m.lock()
            }
        });
        let weak = Rc::downgrade(m);
        m.window.connect_realize(move |window| {
            if let Some(surface) = window.surface() {
                let weak = weak.clone();
                surface.connect_width_notify(move |surface| {
                    if let Some(m) = weak.upgrade() {
                        m.resize_workspace(surface.width());
                    }
                });
            }
        });
    }

    pub fn select(&self, page: &str, unlocked: bool) {
        self.bar.set_visible(unlocked);
        self.locked.set_visible(!unlocked);
        if page == "sessions" {
            self.vault.remove_css_class("current");
        } else {
            self.vault.add_css_class("current");
        }
        for (name, button) in &self.nav {
            if *name == page {
                button.add_css_class("current")
            } else {
                button.remove_css_class("current")
            }
            button.update_state(&[gtk::accessible::State::Selected(Some(*name == page))]);
        }
    }
}

impl Manager {
    pub(super) fn resize_workspace(&self, width: i32) {
        if width <= 0 {
            return;
        }
        self.hosts
            .resize(width - segments::RAIL - segments::DIVIDER);
    }
}
