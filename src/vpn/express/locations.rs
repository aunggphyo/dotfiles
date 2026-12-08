use super::{
    backend::{self, Connection},
    ip,
    state::Controller,
    ui::{button, label, location_button, row},
};
use gtk4::{self as gtk, prelude::*};
use std::cell::RefCell;

pub fn render(
    list: &gtk::Box,
    search: &gtk::SearchEntry,
    list_key: &RefCell<String>,
    c: &Controller,
) {
    let m = c.model.borrow();
    // Rebuild only when list data/search/selection changes; preserve scroll
    // and keyboard focus during duration ticks and unrelated IP updates.
    let query = search.text().to_lowercase();
    let key = format!(
        "{query}:{:?}:{:?}:{:?}:{}:{}:{}",
        m.regions,
        m.preferences.favorites,
        m.preferences.recent,
        m.region,
        m.regions_loading,
        c.busy.get()
    );
    if *list_key.borrow() == key {
        return;
    }
    list_key.replace(key);
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    if m.regions_loading {
        list.append(&label("Loading locations…", "vpn-secondary"));
    }
    let mut shown = std::collections::HashSet::new();
    for (heading, ids) in [
        ("FAVORITES", &m.preferences.favorites),
        ("RECENT", &m.preferences.recent),
        ("ALL LOCATIONS", &m.regions),
    ] {
        let filtered: Vec<_> = ids
            .iter()
            .filter(|id| {
                id.as_str() != "smart"
                    && m.regions.contains(id)
                    && (backend::location(id).to_lowercase().contains(&query)
                        || id.contains(&query))
                    && shown.insert((*id).clone())
            })
            .collect();
        if filtered.is_empty() {
            continue;
        }
        let heading_label = label(heading, "vpn-secondary");
        heading_label.set_xalign(0.);
        heading_label.set_margin_top(4);
        list.append(&heading_label);
        for id in filtered {
            let line = row();
            let current = m.connection == Connection::Connected && &m.region == id;
            let select = location_button(
                id,
                &ip::region_flag(id),
                "vpn-list-flag",
                &backend::location(id),
                if current { "✓" } else { "" },
                "vpn-selected-check",
            );
            if current {
                select.add_css_class("vpn-selected-location");
            }
            select.set_sensitive(!c.busy.get() && m.connection.operable());
            if current {
                select.set_tooltip_text(Some("Currently connected"));
            }
            let star = button(
                if m.preferences.favorites.contains(id) {
                    "★"
                } else {
                    "☆"
                },
                "Toggle favorite location",
            );
            let id = id.clone();
            let app = c.app.clone();
            let chosen = id.clone();
            // Send actions through the same application command dispatcher.
            select.connect_clicked(move |_| {
                app.activate_action("connect", Some(&chosen.to_variant()))
            });
            let app = c.app.clone();
            star.add_css_class("vpn-icon-button");
            star.connect_clicked(move |_| app.activate_action("favorite", Some(&id.to_variant())));
            line.append(&select);
            line.append(&star);
            list.append(&line);
        }
    }
    if shown.is_empty() && !m.regions_loading {
        list.append(&label(
            "No locations. Try Reload locations.",
            "vpn-secondary",
        ));
    }
}
