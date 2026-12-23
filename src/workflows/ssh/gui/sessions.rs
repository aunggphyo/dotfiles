//! Tabs own split trees. Closing a leaf collapses only its immediate divider.
use super::{
    terminal::{Pane, State, Target},
    window::Manager,
    *,
};
use crate::workflows::ssh::vault::TerminalSettings;
use std::cell::{Cell, RefCell};
use vte4::prelude::*;

use gtk::gdk::Key;
const PAGE_KEYS: [Key; 2] = [Key::Page_Up, Key::Page_Down];
const PANE_KEYS: &[(Key, Action, &str)] = &[
    (Key::c, Action::Copy, "Copy selection"),
    (Key::v, Action::Paste, "Paste clipboard"),
    (Key::f, Action::Search, "Search terminal output"),
    (Key::d, Action::SplitVertical, "Split vertically"),
];
pub(super) fn terminal_shortcuts() -> Vec<(String, &'static str)> {
    let mut rows = vec![];
    for (k, action) in PAGE_KEYS.into_iter().zip(["Previous tab", "Next tab"]) {
        rows.push((
            format!("Ctrl+{}", k.name().unwrap().replace('_', " ")),
            action,
        ));
    }
    for &(key, _, action) in PANE_KEYS {
        rows.push((
            format!("Ctrl+Shift+{}", key.name().unwrap().to_uppercase()),
            action,
        ));
    }
    rows
}
#[derive(Clone, Copy)]
enum Action {
    SplitVertical,
    SplitHorizontal,
    Search,
    Reconnect,
    Duplicate,
    External,
    FocusNext,
    Copy,
    Paste,
    Clear,
    Reset,
    Disconnect,
    ClosePane,
}

struct Tab {
    id: u64,
    title: gtk::Box,
    root: gtk::Box,
    selected: Cell<u64>,
    panes: RefCell<Vec<Rc<Pane>>>,
}
impl Tab {
    fn active(&self) -> Option<Rc<Pane>> {
        self.panes
            .borrow()
            .iter()
            .find(|p| p.id == self.selected.get())
            .cloned()
    }
}
pub struct Sessions {
    pub root: gtk::Overlay,
    pub strip: gtk::Box,
    titles: gtk::Box,
    scroll: gtk::ScrolledWindow,
    active_view: Cell<bool>,
    pub prefs: RefCell<TerminalSettings>,
    window: glib::WeakRef<gtk::ApplicationWindow>,
    book: gtk::Notebook,
    tabs: RefCell<Vec<Rc<Tab>>>,
    next: Cell<u64>,
    new_terminal_button: gtk::Button,
    local_count: Cell<u64>,
    external_item: glib::WeakRef<gtk::Button>,
    menu: gtk::MenuButton,
    close_item: glib::WeakRef<gtk::Button>,
    reconnect_item: glib::WeakRef<gtk::Button>,
    tools: gtk::Box,
    status: gtk::Box,
    dot: gtk::Label,
    state: gtk::Label,
    dimensions: gtk::Label,
    disconnect: gtk::Button,
    reconnect: gtk::Button,
    search: gtk::Box,
    query: gtk::Entry,
    case: gtk::ToggleButton,
    retiring: RefCell<Vec<Rc<Pane>>>,
    closing: Cell<bool>,
    clipboard: glib::WeakRef<gtk::gdk::ContentProvider>,
}

fn disconnect_question(count: usize, includes_local: bool) -> String {
    if includes_local {
        return if count == 1 {
            "Close the running local terminal?".into()
        } else {
            format!("Close {count} active terminal sessions?")
        };
    }
    if count == 1 {
        "Disconnect 1 active SSH session?".into()
    } else {
        format!("Disconnect {count} active SSH sessions?")
    }
}

fn menu_button(name: &'static str, title: &str) -> gtk::MenuButton {
    let b = gtk::MenuButton::builder()
        .child(&icon(name))
        .tooltip_text(title)
        .build();
    b.add_css_class("flat");
    b.add_css_class("ssh-icon-button");
    b.update_property(&[gtk::accessible::Property::Label(title)]);
    b
}
fn set_dot(dot: &gtk::Label, state: State) {
    let class = match state {
        State::Lost | State::Failed => "failed",
        State::Reconnecting | State::Connecting => "connecting",
        State::Connected => "connected",
        State::Disconnected => "disconnected",
    };
    dot.set_css_classes(&["ssh-dot", class]);
    dot.set_tooltip_text(Some(state.label()));
}
fn bind_button(b: &gtk::Button, m: &Rc<Manager>, action: impl Fn(&Rc<Manager>) + 'static) {
    let weak = Rc::downgrade(m);
    b.connect_clicked(move |_| {
        if let Some(m) = weak.upgrade()
            && m.unlocked.get()
        {
            action(&m);
        }
    });
}
impl Sessions {
    pub fn new() -> Self {
        let root = gtk::Overlay::new();
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.set_child(Some(&body));
        let book = gtk::Notebook::builder()
            .show_border(false)
            .show_tabs(false)
            .scrollable(true)
            .vexpand(true)
            .visible(false)
            .build();
        book.add_css_class("ssh-book");
        body.append(&book);
        // Keep the notebook and its VTE children mounted; only the tab strip
        // lives in the shared title bar.
        let tools = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let strip = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        strip.set_hexpand(true);
        let titles = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_width(true)
            .child(&titles)
            .build();
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let adjustment = scroll.hadjustment();
        wheel.connect_scroll(move |_, _, dy| {
            adjustment.set_value(adjustment.value() + dy * 48.);
            glib::Propagation::Stop
        });
        scroll.add_controller(wheel);
        strip.append(&scroll);
        let new_terminal_button = icon_button("plus", "New Terminal");
        segments::leading(&strip, &new_terminal_button);
        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        strip.append(&spacer);
        let menu = menu_button("ellipsis", "More actions");
        let status = segments::footer();
        status.add_css_class("ssh-session-status");
        let dot = label("●");
        let state = label("");
        state.set_hexpand(true);
        let dimensions = label("");
        let disconnect = button("Disconnect");
        disconnect.add_css_class("flat");
        disconnect.add_css_class("destructive-action");
        let reconnect = gtk::Button::new();
        set_action_caption(&reconnect, "refresh-cw", "Reconnect");
        reconnect.add_css_class("flat");
        dot.set_margin_start(12);
        state.set_margin_start(8);
        dimensions.set_margin_end(12);
        status.append(&dot);
        status.append(&state);
        status.append(&dimensions);
        segments::trailing(&status, &disconnect);
        segments::trailing(&status, &reconnect);
        status.append(&tools);
        dimensions.set_ellipsize(gtk::pango::EllipsizeMode::End);
        status.set_visible(false);
        body.append(&status);
        let search = gtk::Box::builder()
            .spacing(0)
            .halign(gtk::Align::End)
            .valign(gtk::Align::Start)
            .margin_top(40)
            .margin_end(12)
            .visible(false)
            .build();
        search.add_css_class("ssh-find");
        let query = gtk::Entry::builder()
            .placeholder_text("Find in terminal")
            .width_chars(18)
            .build();
        query.update_property(&[gtk::accessible::Property::Label("Find in terminal")]);
        let case = gtk::ToggleButton::builder()
            .label("Aa")
            .tooltip_text("Match case")
            .build();
        search.append(&query);
        segments::trailing(&search, &case);
        root.add_overlay(&search);
        Self {
            window: Default::default(),
            root,
            book,
            strip,
            titles,
            scroll,
            active_view: Cell::new(false),
            tools,
            new_terminal_button,
            local_count: Cell::new(0),
            external_item: Default::default(),
            menu,
            close_item: Default::default(),
            reconnect_item: Default::default(),
            status,
            dot,
            state,
            dimensions,
            disconnect,
            reconnect,
            search,
            query,
            case,
            prefs: Default::default(),
            tabs: Default::default(),
            next: Default::default(),
            retiring: Default::default(),
            closing: Default::default(),
            clipboard: Default::default(),
        }
    }

    pub fn bind(&self, m: &Rc<Manager>) {
        self.window.set(Some(&m.window));
        bind_button(&self.new_terminal_button, m, |m| m.sessions.new_terminal(m));
        for (glyph, title, action) in [
            ("columns-2", "Split vertical", Action::SplitVertical),
            ("rows-2", "Split horizontal", Action::SplitHorizontal),
            ("search", "Search terminal", Action::Search),
        ] {
            let b = icon_button(glyph, title);
            bind_button(&b, m, move |m| m.sessions.action(m, action));
            segments::trailing(&self.tools, &b);
        }
        segments::trailing(&self.tools, &self.menu);
        let actions = action_menu::ActionMenu::new(&self.menu);
        for (title, glyph, action) in [
            ("Reconnect", "refresh-cw", Action::Reconnect),
            ("Duplicate session", "copy", Action::Duplicate),
            (
                "Open in External Terminal",
                "external-link",
                Action::External,
            ),
            ("Focus next pane", "columns-2", Action::FocusNext),
            ("Copy", "copy", Action::Copy),
            ("Paste", "clipboard-paste", Action::Paste),
            ("Clear scrollback", "eraser", Action::Clear),
            ("Reset terminal", "rotate-cw", Action::Reset),
            ("Disconnect", "unplug", Action::Disconnect),
            ("Close pane", "x", Action::ClosePane),
        ] {
            if matches!(action, Action::Clear | Action::Disconnect) {
                actions.separator();
            }
            let item = actions.item(title, glyph, m, move |m| m.sessions.action(m, action));
            if matches!(action, Action::External) {
                self.external_item.set(Some(&item));
            }
            if matches!(action, Action::Reconnect) {
                self.reconnect_item.set(Some(&item));
            }
            if matches!(action, Action::ClosePane) {
                self.close_item.set(Some(&item));
            }
            if matches!(action, Action::Disconnect | Action::ClosePane) {
                item.add_css_class("destructive-action");
            }
        }
        bind_button(&self.disconnect, m, |m| {
            m.sessions.action(m, Action::Disconnect)
        });
        bind_button(&self.reconnect, m, |m| {
            m.sessions.action(m, Action::Reconnect)
        });
        for (glyph, title) in [
            ("chevron-left", "Previous match"),
            ("chevron-right", "Next match"),
            ("x", "Close search"),
        ] {
            let b = icon_button(glyph, title);
            bind_button(&b, m, move |m| match title {
                "Close search" => m.sessions.hide_search(),
                _ => m.sessions.find(title == "Previous match"),
            });
            segments::trailing(&self.search, &b);
        }
        let weak = Rc::downgrade(m);
        self.query.connect_activate(move |_| {
            if let Some(m) = weak.upgrade() {
                m.sessions.find(false);
            }
        });
        let weak = Rc::downgrade(m);
        self.query.connect_changed(move |_| {
            if let Some(m) = weak.upgrade() {
                m.sessions.pattern();
            }
        });
        let weak = Rc::downgrade(m);
        self.case.connect_toggled(move |_| {
            if let Some(m) = weak.upgrade() {
                m.sessions.pattern();
            }
        });
        let weak = Rc::downgrade(m);
        self.book.connect_page_notify(move |_| {
            if let Some(m) = weak.upgrade().filter(|m| m.unlocked.get()) {
                m.sessions.update();
                m.sessions.hide_search();
                m.sessions.reveal_tab();
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(m);
        keys.connect_key_pressed(move |_, key, _, mods| {
            use gtk::gdk::{Key, ModifierType as Mod};
            let Some(m) = weak.upgrade().filter(|m| m.unlocked.get()) else {
                return glib::Propagation::Proceed;
            };
            let s = &m.sessions;
            let mods = mods & gtk::accelerator_get_default_mod_mask();
            if s.menu.is_active() {
                return glib::Propagation::Proceed;
            }
            if key == Key::Escape && s.search.is_visible() {
                s.hide_search();
            } else if mods == Mod::CONTROL_MASK && PAGE_KEYS.contains(&key) {
                let len = s.book.n_pages();
                if let Some(i) = s.book.current_page() {
                    s.book.set_current_page(Some(
                        (i + if key == PAGE_KEYS[0] { len - 1 } else { 1 }) % len,
                    ));
                }
            } else if mods == Mod::CONTROL_MASK | Mod::SHIFT_MASK {
                match key.to_lower() {
                    Key::t => s.new_terminal(&m),
                    Key::w => {
                        if let Some(tab) = s.current() {
                            s.close(&m, tab, None);
                        }
                    }
                    k => {
                        if let Some((_, action, _)) = PANE_KEYS.iter().find(|(key, _, _)| *key == k)
                        {
                            s.action(&m, *action)
                        } else {
                            return glib::Propagation::Proceed;
                        }
                    }
                }
            } else {
                return glib::Propagation::Proceed;
            }
            glib::Propagation::Stop
        });
        self.root.add_controller(keys);
    }
    #[cfg(test)]
    pub fn created(&self) -> u64 {
        self.next.get()
    }

    pub fn new_terminal(&self, m: &Rc<Manager>) {
        self.open_target(m, Target::Local, None);
    }
    pub(super) fn has_tabs(&self) -> bool {
        self.book.n_pages() != 0
    }

    fn current(&self) -> Option<Rc<Tab>> {
        self.tabs
            .borrow()
            .get(self.book.current_page()? as usize)
            .cloned()
    }
    fn active(&self) -> Option<Rc<Pane>> {
        self.current()?.active()
    }
    fn panes(&self) -> Vec<Rc<Pane>> {
        self.tabs
            .borrow()
            .iter()
            .flat_map(|t| t.panes.borrow().clone())
            .collect()
    }
    pub fn count(&self) -> usize {
        self.panes().iter().filter(|p| p.state.get().live()).count()
    }
    pub fn configure(&self, prefs: &TerminalSettings) {
        self.prefs.replace(prefs.clone());
        for p in self.panes() {
            p.configure(prefs);
        }
        self.update();
    }
    pub fn lock(&self) {
        self.menu.popdown();
        self.search.set_visible(false);
        self.query.set_text("");
        for p in self.panes() {
            p.lock();
        }
        let clip = self.root.clipboard();
        if let Some(provider) = self.clipboard.upgrade()
            && clip.content() == Some(provider)
        {
            let _ = clip.set_content(gtk::gdk::ContentProvider::NONE);
        }
    }
    pub fn focus(&self) {
        if self.root.is_mapped()
            && let Some(p) = self.active()
        {
            p.terminal.grab_focus();
        }
    }
    pub fn activate(&self, tab: u64, id: u64) {
        if let Some(t) = self.current()
            && t.id == tab
            && t.panes.borrow().iter().any(|pane| pane.id == id)
        {
            t.selected.set(id);
            self.update();
        }
    }
    pub fn dimensions(&self) {
        if let Some(p) = self.active() {
            let kind = if p.is_local() { "Local" } else { "SSH" };
            let port = p
                .port
                .get()
                .map(|n| format!("  ·  Port {n}"))
                .unwrap_or_default();
            self.dimensions.set_label(&format!(
                "{kind}{port}  ·  {} × {}",
                p.terminal.column_count(),
                p.terminal.row_count()
            ));
        }
    }
    pub fn set_active_view(&self, active: bool) {
        self.active_view.set(active);
        self.highlight_tab();
        if active {
            self.reveal_tab();
        }
    }

    fn highlight_tab(&self) {
        let active = self.book.current_page().filter(|_| self.active_view.get());
        for (i, t) in self.tabs.borrow().iter().enumerate() {
            if Some(i as u32) == active {
                t.title.add_css_class("current")
            } else {
                t.title.remove_css_class("current")
            }
        }
    }

    fn reveal_tab(&self) {
        let Some(tab) = self.current() else { return };
        let list = self.titles.downgrade();
        let scroll = self.scroll.downgrade();
        tab.title.add_tick_callback(move |tab, _| {
            if let (Some(list), Some(scroll)) = (list.upgrade(), scroll.upgrade()) {
                if tab.width() == 0 {
                    return glib::ControlFlow::Continue;
                }
                if let Some(rect) = tab.compute_bounds(&list) {
                    scroll
                        .hadjustment()
                        .clamp_page(rect.x().into(), (rect.x() + rect.width()).into());
                }
            }
            glib::ControlFlow::Break
        });
    }

    pub fn update(&self) {
        self.highlight_tab();
        let visible = self.has_tabs();
        self.book.set_visible(visible);
        self.scroll.set_visible(visible);
        self.status.set_visible(visible);
        if let Some(item) = self.close_item.upgrade() {
            item.set_sensitive(
                self.current()
                    .is_some_and(|tab| tab.panes.borrow().len() > 1),
            );
        }
        if let Some(p) = self.active() {
            let state = p.state.get();
            set_dot(&self.dot, state);
            self.state.set_label(match (p.is_local(), state) {
                (true, State::Connected) => "Running",
                (true, State::Connecting | State::Reconnecting) => "Starting",
                (true, State::Disconnected) => "Exited",
                _ => state.label(),
            });
            if let Some(item) = self.external_item.upgrade() {
                item.set_visible(!p.is_local());
            }
            if let Some(item) = self.reconnect_item.upgrade() {
                item.set_sensitive(!state.live());
            }
            self.disconnect.set_visible(state.live());
            self.reconnect.set_visible(!state.live());
            self.dimensions();
        }
    }
    pub fn open(&self, m: &Rc<Manager>, name: String, split: Option<gtk::Orientation>) {
        self.open_target(m, Target::Ssh(name), split);
    }

    fn open_target(&self, m: &Rc<Manager>, target: Target, split: Option<gtk::Orientation>) {
        if !m.unlocked.get() || self.closing.get() {
            return;
        }
        let pane = self.insert(m, target, split);
        pane.start(m, None);
        self.focus();
    }

    fn insert(&self, m: &Rc<Manager>, target: Target, split: Option<gtk::Orientation>) -> Rc<Pane> {
        m.page("sessions");
        self.hide_search();
        let id = self.next.get() + 1;
        self.next.set(id);
        if let Some(axis) = split
            && let Some(tab) = self.current()
            && let Some(old) = tab.active()
        {
            let p = Pane::new(m, id, tab.id, target);
            let slot = old.frame.parent().and_downcast::<gtk::Box>().unwrap();
            let first = gtk::Box::new(gtk::Orientation::Vertical, 0);
            let second = gtk::Box::new(gtk::Orientation::Vertical, 0);
            let divider = gtk::Paned::builder()
                .orientation(axis)
                .hexpand(true)
                .vexpand(true)
                .resize_start_child(true)
                .resize_end_child(true)
                .build();
            divider.add_css_class("ssh-split");
            self.release_focus(&old.frame);
            slot.remove(&old.frame);
            first.append(&old.frame);
            second.append(&p.frame);
            divider.set_start_child(Some(&first));
            divider.set_end_child(Some(&second));
            slot.append(&divider);
            old.close.set_visible(true);
            p.close.set_visible(true);
            tab.panes.borrow_mut().push(p.clone());
            tab.selected.set(id);
            p
        } else {
            let name = match &target {
                Target::Ssh(host) => host.clone(),
                Target::Local => {
                    let number = self.local_count.get() + 1;
                    self.local_count.set(number);
                    if number == 1 {
                        "Terminal".to_string()
                    } else {
                        format!("Terminal {number}")
                    }
                }
            };
            let p = Pane::new(m, id, id, target);
            let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
            root.append(&p.frame);
            let title = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            title.add_css_class("ssh-tab");
            let switch = gtk::Button::builder().tooltip_text(&name).build();
            switch.add_css_class("ssh-tab-switch");
            switch.update_property(&[gtk::accessible::Property::Label(&name)]);
            let caption = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            switch.set_child(Some(&caption));
            title.append(&switch);
            bind_button(&switch, m, move |m| {
                m.discard(move |m| {
                    let index = m.sessions.tabs.borrow().iter().position(|t| t.id == id);
                    if let Some(index) = index {
                        m.sessions.book.set_current_page(Some(index as u32));
                        m.page("sessions");
                        m.sessions.focus();
                    }
                });
            });
            caption.append(&icon("terminal"));
            let text = ellipsized(&name);
            text.set_width_chars(name.chars().count().clamp(4, 16) as i32);
            text.set_max_width_chars(16);
            caption.append(&text);
            let close = icon_button("x", "Close tab");
            close.add_css_class("ssh-close-tab");
            close.set_focus_on_click(false);
            close.set_child(Some(&outline("x", 14)));
            title.append(&close);
            let tab = Rc::new(Tab {
                id,
                root,
                title,
                selected: Cell::new(id),
                panes: RefCell::new(vec![p.clone()]),
            });
            let weak = Rc::downgrade(&tab);
            bind_button(&close, m, move |m| {
                if let Some(t) = weak.upgrade() {
                    m.sessions.close(m, t, None);
                }
            });
            self.tabs.borrow_mut().push(tab.clone());
            self.titles.append(&tab.title);
            let i = self.book.append_page(&tab.root, gtk::Widget::NONE);
            self.book.set_current_page(Some(i));
            self.reveal_tab();
            p
        }
    }
    pub(super) fn close_pane(&self, m: &Rc<Manager>, tab_id: u64, id: u64) {
        if let Some(tab) = self
            .current()
            .filter(|t| t.id == tab_id && t.panes.borrow().len() > 1)
        {
            self.close(m, tab, Some(id));
        }
    }

    fn close(&self, m: &Rc<Manager>, tab: Rc<Tab>, pane: Option<u64>) {
        let live = tab
            .panes
            .borrow()
            .iter()
            .filter(|p| pane.is_none_or(|id| id == p.id) && p.state.get().live())
            .count();
        let local = tab.panes.borrow().iter().any(|p| p.is_local());
        let close = move |m: &Rc<Manager>| m.sessions.remove(m, tab, pane);
        if live > 0 && self.prefs.borrow().confirm_close {
            let kind = if pane.is_some() {
                Confirmation::ClosePane
            } else {
                Confirmation::CloseTab
            };
            m.confirm(&disconnect_question(live, local), kind, close);
        } else {
            close(m);
        }
    }
    fn remove(&self, m: &Rc<Manager>, tab: Rc<Tab>, pane: Option<u64>) {
        let Some(index) = self.tabs.borrow().iter().position(|t| t.id == tab.id) else {
            return;
        };
        if let Some(id) = pane {
            // A delayed confirmation or second click must never close the tab.
            if tab.panes.borrow().len() <= 1 {
                return;
            }
            let Some(i) = tab.panes.borrow().iter().position(|p| p.id == id) else {
                return;
            };
            let p = tab.panes.borrow_mut().remove(i);
            let slot = p.frame.parent().unwrap();
            let divider = slot.parent().and_downcast::<gtk::Paned>().unwrap();
            let parent = divider.parent().and_downcast::<gtk::Box>().unwrap();
            let sibling = if divider.start_child().as_ref() == Some(&slot) {
                divider.end_child()
            } else {
                divider.start_child()
            }
            .and_downcast::<gtk::Box>()
            .unwrap();
            // Prefer the closest leaf of the surviving subtree, even when
            // another split lies between it and this divider.
            let next = if tab.selected.get() == id {
                let origin = p.frame.compute_bounds(&tab.root);
                tab.panes
                    .borrow()
                    .iter()
                    .filter(|other| other.frame.is_ancestor(&sibling))
                    .min_by_key(|other| {
                        let Some((a, b)) = origin.zip(other.frame.compute_bounds(&tab.root)) else {
                            return 0;
                        };
                        let dx = a.x() + a.width() / 2. - b.x() - b.width() / 2.;
                        let dy = a.y() + a.height() / 2. - b.y() - b.height() / 2.;
                        (dx * dx + dy * dy) as u64
                    })
                    .expect("split sibling has a terminal")
                    .id
            } else {
                tab.selected.get()
            };
            self.release_focus(&divider);
            let child = sibling.first_child().unwrap();
            sibling.remove(&child);
            parent.remove(&divider);
            parent.append(&child);
            tab.selected.set(next);
            if tab.panes.borrow().len() == 1 {
                tab.panes.borrow()[0].close.set_visible(false);
            }
            self.retire(p);
            self.update();
            self.hide_search();
        } else {
            let count = self.book.n_pages();
            let page = index as u32;
            let current = self.book.current_page() == Some(page);
            if count == 1 {
                // Leave the notebook before GTK removes its last page, even
                // if the user closes a background tab from the vault.
                if m.has_draft() {
                    m.discard(move |m| m.sessions.remove(m, tab, None));
                    return;
                }
                m.hosts_home();
            } else if current {
                // Select the neighbor before GTK renumbers the pages.
                let next = if page + 1 < count { page + 1 } else { page - 1 };
                self.book.set_current_page(Some(next));
            }
            self.release_focus(&tab.root);
            self.tabs.borrow_mut().remove(index);
            self.titles.remove(&tab.title);
            self.book.remove_page(Some(page));
            for p in tab.panes.take() {
                self.retire(p);
            }
            self.update();
            if current && self.active_view.get() {
                self.focus();
                self.reveal_tab();
            }
        }
    }
    // VTE needs focus-out while its input method is still realized.
    fn release_focus(&self, subtree: &impl IsA<gtk::Widget>) {
        if let Some(window) = self.window.upgrade()
            && gtk::prelude::GtkWindowExt::focus(&window).is_some_and(|w| w.is_ancestor(subtree))
        {
            gtk::prelude::GtkWindowExt::set_focus(&window, gtk::Widget::NONE);
        }
    }
    fn retire(&self, p: Rc<Pane>) {
        if p.state.get().live() {
            self.retiring.borrow_mut().push(p.clone());
            p.stop();
        }
    }
    pub fn exited(&self, id: u64) {
        self.retiring.borrow_mut().retain(|p| p.id != id);
        self.update();
        if self.closing.get() && self.count() == 0 && self.retiring.borrow().is_empty() {
            let w = self.window.clone();
            glib::idle_add_local_once(move || {
                if let Some(w) = w.upgrade() {
                    w.close();
                }
            });
        }
    }
    pub fn request_close(&self, m: &Rc<Manager>) -> bool {
        let count = self.count();
        if count == 0 && self.retiring.borrow().is_empty() {
            return false;
        }
        if self.closing.get() {
            return true;
        }
        let stop = |m: &Rc<Manager>| {
            m.sessions.closing.set(true);
            for p in m.sessions.panes() {
                p.stop();
            }
        };
        if count > 0 && self.prefs.borrow().confirm_close {
            let local = self
                .panes()
                .iter()
                .any(|p| p.is_local() && p.state.get().live());
            m.confirm(
                &disconnect_question(count, local),
                Confirmation::Exit,
                move |m| {
                    if m.sessions.count() == 0 && m.sessions.retiring.borrow().is_empty() {
                        m.window.close();
                    } else {
                        stop(m);
                    }
                },
            );
        } else {
            stop(m);
        }
        true
    }
    pub fn copy(&self, t: &vte4::Terminal) {
        if let Some(text) = t.text_selected(vte4::Format::Text) {
            let provider = gtk::gdk::ContentProvider::for_value(&text.as_str().to_value());
            if t.clipboard().set_content(Some(&provider)).is_ok() {
                self.clipboard.set(Some(&provider));
            }
        }
    }
    fn action(&self, m: &Rc<Manager>, action: Action) {
        if !m.unlocked.get() {
            return;
        }
        let Some(p) = self.active() else { return };
        match action {
            Action::SplitVertical => {
                self.open_target(m, p.target.clone(), Some(gtk::Orientation::Horizontal))
            }
            Action::SplitHorizontal => {
                self.open_target(m, p.target.clone(), Some(gtk::Orientation::Vertical))
            }
            Action::Duplicate => self.open_target(m, p.target.clone(), None),
            Action::External => {
                if let Target::Ssh(name) = &p.target {
                    m.connect_external(name.clone(), None)
                }
            }
            Action::Reconnect => {
                p.start(m, None);
                self.focus();
            }
            Action::Disconnect => p.stop(),
            Action::ClosePane => self.close_pane(m, p.tab, p.id),
            Action::FocusNext => {
                if let Some(tab) = self.current() {
                    let panes = tab.panes.borrow();
                    if let Some(i) = panes.iter().position(|x| x.id == p.id) {
                        panes[(i + 1) % panes.len()].terminal.grab_focus();
                    }
                }
            }
            Action::Clear => p.terminal.reset(false, true),
            Action::Reset => p.terminal.reset(true, false),
            Action::Copy => self.copy(&p.terminal),
            Action::Paste => self.paste(m),
            Action::Search => {
                self.search.set_visible(true);
                self.query.grab_focus();
                self.pattern();
            }
        }
    }
    pub fn paste(&self, m: &Rc<Manager>) {
        let Some(p) = self.active() else { return };
        let weak = Rc::downgrade(m);
        let generation = m.view_generation.get();
        // A clipboard reply for the previous shell must not reach a reconnect.
        let attempt = p.generation();
        let id = p.id;
        p.terminal
            .clipboard()
            .read_text_async(gio::Cancellable::NONE, move |result| {
                if let Ok(Some(text)) = result
                    && let Some(m) = weak.upgrade()
                    && m.unlocked.get()
                    && generation == m.view_generation.get()
                    && let Some(p) = m.sessions.active()
                    && p.id == id
                    && p.generation() == attempt
                    && p.state.get().live()
                {
                    p.terminal.paste_text(&text);
                }
            });
    }
    fn pattern(&self) {
        if !self.search.is_visible() {
            return;
        }
        if let Some(p) = self.active() {
            // PCRE2_MULTILINE and PCRE2_CASELESS. Quote arbitrary input literally.
            let flags = 0x400 | if self.case.is_active() { 0 } else { 8 };
            let text = self.query.text();
            let regex = (!text.is_empty())
                .then(|| {
                    vte4::Regex::for_search(
                        &format!(r"\Q{}\E", text.replace(r"\E", r"\E\\E\Q")),
                        flags,
                    )
                    .ok()
                })
                .flatten();
            p.terminal.search_set_regex(regex.as_ref(), 0);
        }
    }
    fn find(&self, back: bool) {
        if self.search.is_visible()
            && let Some(p) = self.active()
            && p.terminal.search_get_regex().is_some()
        {
            if back {
                p.terminal.search_find_previous();
            } else {
                p.terminal.search_find_next();
            }
        }
    }
    fn hide_search(&self) {
        self.search.set_visible(false);
        self.query.set_text("");
        if let Some(p) = self.active() {
            p.terminal.search_set_regex(None, 0);
        }
        self.focus();
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires a GTK display and an isolated SSH Manager test home"]
fn tab_close_navigation() {
    assert_eq!(
        std::env::var("HOME").unwrap(),
        std::env::var("ARCH_SSH_GUI_FIXTURE").unwrap()
    );
    gtk::init().unwrap();
    let app = gtk::Application::new(None::<&str>, gio::ApplicationFlags::NON_UNIQUE);
    app.register(gio::Cancellable::NONE).unwrap();
    glib::MainContext::default().block_on(async {
        let m = Manager::new(&app, Route::Hosts);
        while m.is_busy() {
            glib::timeout_future(std::time::Duration::from_millis(20)).await;
        }
        m.unlocked.set(true);
        m.workspace.set_child(Some(&m.content));
        m.window.set_opacity(0.01);
        m.window.present();
        let s = &m.sessions;
        let add = || {
            s.insert(&m, Target::Local, None);
            s.current().unwrap()
        };
        let close = |tab: &Tab| {
            tab.title
                .last_child()
                .and_downcast::<gtk::Button>()
                .unwrap()
                .emit_clicked()
        };
        let a = add();
        let b = add();
        let c = add();
        let d = add();
        let e = add();
        s.book.set_current_page(Some(2));
        for (closing, active) in [(&a, &c), (&e, &c), (&c, &d), (&d, &b)] {
            close(closing);
            assert_eq!(s.current().unwrap().id, active.id);
            assert!(active.title.has_css_class("current"));
            assert_eq!(m.stack.visible_child_name().as_deref(), Some("sessions"));
        }
        close(&b);
        assert!(!s.has_tabs());
        assert!(m.chrome.vault.has_css_class("current"));
        assert_eq!(m.stack.visible_child_name().as_deref(), Some("hosts"));
        let last = add();
        m.page("settings");
        m.selected.replace(Some("fixture".into()));
        close(&last);
        assert_eq!(m.stack.visible_child_name().as_deref(), Some("hosts"));
        assert!(m.selected.borrow().is_none());
        assert!(!m.hosts.details.is_visible());
        assert!(!s.scroll.is_visible());
        assert!(s.new_terminal_button.is_mapped());
        m.window.destroy();
    });
}

#[cfg(test)]
#[test]
#[ignore = "requires a GTK display and isolated SSH Manager test home"]
fn workspace_lifecycle() {
    use std::time::Duration;
    assert_eq!(
        std::env::var("HOME").unwrap(),
        std::env::var("ARCH_SSH_GUI_FIXTURE").unwrap()
    );
    gtk::init().unwrap();
    let app = gtk::Application::new(None::<&str>, gio::ApplicationFlags::NON_UNIQUE);
    app.register(gio::Cancellable::NONE).unwrap();
    glib::MainContext::default().block_on(async {
        let m = Manager::new(&app, Route::Sessions);
        for _ in 0..250 {
            if !m.is_busy() {
                break;
            }
            glib::timeout_future(Duration::from_millis(20)).await;
        }
        assert!(!m.is_busy());
        m.unlocked.set(true);
        let s = &m.sessions;
        m.workspace.set_child(Some(&m.content));
        m.window.set_opacity(0.01);
        m.window.present();
        s.prefs.borrow_mut().confirm_close = false;
        for (name, axis) in [
            ("Gateway", None),
            ("Staging", None),
            ("Staging", Some(gtk::Orientation::Horizontal)),
            ("Staging", Some(gtk::Orientation::Vertical)),
        ] {
            let p = s.insert(&m, Target::Ssh(name.into()), axis);
            p.local_child();
            s.update();
            s.focus();
            s.active()
                .unwrap()
                .terminal
                .feed(format!("deploy@{}:~$ ", name.to_lowercase()).as_bytes());
        }
        glib::timeout_future(Duration::from_millis(350)).await;
        let capture = |path: &str| {
            let snap = gtk::Snapshot::new();
            m.chrome
                .title
                .parent()
                .unwrap()
                .snapshot_child(&m.chrome.title, &snap);
            m.window
                .renderer()
                .unwrap()
                .render_texture(&snap.to_node().unwrap(), None)
                .save_to_png(format!("{path}.tabs.png"))
                .unwrap();
            let snap = gtk::Snapshot::new();
            m.stack.snapshot_child(&s.root, &snap);
            let node = snap.to_node().unwrap();
            m.window
                .renderer()
                .unwrap()
                .render_texture(&node, None)
                .save_to_png(path)
                .unwrap();
        };
        if let Ok(path) = std::env::var("ARCH_SSH_CAPTURE") {
            capture(&path);
        }
        let tab = s.current().unwrap();
        let title = &tab.title;
        assert!(title.has_css_class("current"));
        m.chrome.vault.emit_clicked();
        assert_eq!(m.stack.visible_child_name().as_deref(), Some("hosts"));
        assert!(m.chrome.vault.has_css_class("current"));
        assert!(!title.has_css_class("current"));
        assert_eq!(s.book.n_pages(), 2);
        title
            .first_child()
            .and_downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        assert!(title.has_css_class("current"));
        assert!(!m.chrome.vault.has_css_class("current"));
        assert_eq!(s.current().unwrap().id, tab.id);
        glib::timeout_future(Duration::from_millis(100)).await;
        let end = title.compute_bounds(&s.root).unwrap();
        let plus = s.new_terminal_button.compute_bounds(&s.root).unwrap();
        assert!((plus.x() - end.x() - end.width()).abs() < 1.);
        let first = s
            .titles
            .first_child()
            .unwrap()
            .compute_bounds(&s.root)
            .unwrap();
        let vault = m.chrome.vault.compute_bounds(&s.root).unwrap();
        assert!((first.x() - vault.x() - vault.width()).abs() < 1.);
        assert!((end.x() - first.x() - first.width()).abs() < 1.);
        assert_eq!(vault.height(), end.height());
        let tab_widget = title;
        tab_widget.set_state_flags(gtk::StateFlags::PRELIGHT, false);
        glib::timeout_future(Duration::from_millis(150)).await;
        assert_eq!(title.compute_bounds(&s.root).unwrap(), end);
        if let Ok(path) = std::env::var("ARCH_SSH_CAPTURE") {
            capture(&format!("{path}.hover.png"));
        }
        tab_widget.unset_state_flags(gtk::StateFlags::PRELIGHT);
        // Check GTK's focus target even when the compositor keeps another
        // application in the foreground during this test.
        let close = title.last_child().unwrap();
        assert!(close.grab_focus());
        assert_eq!(gtk::prelude::GtkWindowExt::focus(&m.window), Some(close));
        s.focus();
        let panes = tab.panes.borrow().clone();
        let [left, upper, lower] = panes.as_slice() else {
            panic!("missing split")
        };
        assert_eq!(s.active().unwrap().id, lower.id);
        assert!(panes.iter().all(|p| p.close.is_visible()));
        let width = left.terminal.column_count();
        let height = upper.terminal.row_count();
        let keys = s
            .root
            .observe_controllers()
            .iter::<glib::Object>()
            .find_map(|controller| controller.ok()?.downcast::<gtk::EventControllerKey>().ok())
            .unwrap();
        let shortcut = |key: gtk::gdk::Key, mods: gtk::gdk::ModifierType| {
            assert!(keys.emit_by_name::<bool>("key-pressed", &[&key, &0u32, &mods]));
        };
        use gtk::gdk::{Key, ModifierType as Mod};
        shortcut(Key::Page_Up, Mod::CONTROL_MASK);
        assert!(matches!(&s.active().unwrap().target, Target::Ssh(host) if host=="Gateway"));
        shortcut(Key::Page_Down, Mod::CONTROL_MASK);
        glib::timeout_future(Duration::from_millis(70)).await;
        assert_eq!(s.active().unwrap().id, lower.id);
        // Active sessions use the existing confirmation. Cancelling leaves all panes intact.
        s.prefs.borrow_mut().confirm_close = true;
        lower.close.emit_clicked();
        glib::timeout_future(Duration::from_millis(80)).await;
        let dialog = m.prompt.borrow().clone().unwrap();
        dialog
            .last_child()
            .unwrap()
            .first_child()
            .and_downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        glib::timeout_future(Duration::from_millis(80)).await;
        assert_eq!(tab.panes.borrow().len(), 3);
        s.prefs.borrow_mut().confirm_close = false;
        lower.close.emit_clicked();
        for _ in 0..100 {
            if upper.terminal.row_count() > height {
                break;
            }
            glib::timeout_future(Duration::from_millis(20)).await;
        }
        assert_eq!(s.active().unwrap().id, upper.id);
        assert!(upper.terminal.row_count() > height);
        left.stop();
        glib::timeout_future(Duration::from_millis(100)).await;
        assert_eq!(s.state.text(), "Connected");
        assert!(!left.state.get().live());
        s.prefs.borrow_mut().confirm_close = true;
        left.close.emit_clicked();
        glib::timeout_future(Duration::from_millis(100)).await;
        assert!(!upper.close.is_visible());
        assert!(upper.terminal.column_count() > width);
        assert!(
            upper
                .terminal
                .text_format(vte4::Format::Text)
                .unwrap()
                .contains("deploy@staging")
        );
        assert_eq!(tab.root.first_child().unwrap(), upper.frame);
        s.remove(&m, tab.clone(), Some(upper.id));
        s.action(&m, Action::ClosePane);
        assert_eq!(s.book.n_pages(), 2);
        assert_eq!(s.count(), 2);
        s.prefs.borrow_mut().confirm_close = false;
        // Closing the outer leaf promotes a whole nested subtree.
        let right = s.insert(
            &m,
            Target::Ssh("Staging".into()),
            Some(gtk::Orientation::Horizontal),
        );
        let bottom = s.insert(
            &m,
            Target::Ssh("Staging".into()),
            Some(gtk::Orientation::Vertical),
        );
        s.update();
        s.focus();
        glib::timeout_future(Duration::from_millis(80)).await;
        let split = tab.root.first_child().and_downcast::<gtk::Paned>().unwrap();
        split.set_position(300);
        glib::timeout_future(Duration::from_millis(80)).await;
        assert_eq!(split.position(), 300);
        upper.close.emit_clicked();
        assert_eq!(s.active().unwrap().id, bottom.id);
        assert!(tab.root.first_child().unwrap().is::<gtk::Paned>());
        right.close.emit_clicked();
        for _ in 0..8 {
            let p = s.insert(
                &m,
                Target::Ssh("Staging".into()),
                Some(gtk::Orientation::Horizontal),
            );
            p.local_child();
            p.close.emit_clicked();
        }
        for _ in 0..20 {
            s.insert(&m, Target::Ssh("Staging".into()), None);
        }
        glib::timeout_future(Duration::from_millis(90)).await;
        assert!(s.new_terminal_button.is_mapped());
        let ctrl_shift = Mod::CONTROL_MASK | Mod::SHIFT_MASK;
        shortcut(Key::w, ctrl_shift);
        assert_eq!(s.book.n_pages(), 21);
        shortcut(Key::t, ctrl_shift);
        assert_eq!(s.book.n_pages(), 22);
        assert!(s.active().unwrap().is_local());
        while s.book.n_pages() > 1 {
            s.remove(&m, s.current().unwrap(), None);
        }
        s.close(&m, s.current().unwrap(), None);
        assert_eq!(m.stack.visible_child_name().as_deref(), Some("hosts"));
        assert!(m.chrome.vault.has_css_class("current"));
        assert_eq!(s.book.n_pages(), 0);
        for _ in 0..100 {
            if s.retiring.borrow().is_empty() {
                break;
            }
            glib::timeout_future(Duration::from_millis(20)).await;
        }
        assert!(s.retiring.borrow().is_empty());
        m.window.destroy();
    });
}

#[cfg(test)]
#[test]
#[ignore = "requires a GTK display and an isolated SSH Manager test home"]
fn local_terminals_are_independent() {
    use std::time::Duration;
    let home = std::env::var("ARCH_SSH_GUI_FIXTURE").unwrap();
    assert_eq!(std::env::var("HOME").unwrap(), home);
    // Prevent Zsh's first-run wizard in a fresh test home.
    let _ = std::fs::File::create_new(std::path::Path::new(&home).join(".zshrc"));
    gtk::init().unwrap();
    let app = gtk::Application::new(None::<&str>, gio::ApplicationFlags::NON_UNIQUE);
    app.register(gio::Cancellable::NONE).unwrap();
    glib::MainContext::default().block_on(async {
        let m = Manager::new(&app, Route::Hosts);
        while m.is_busy() {
            glib::timeout_future(Duration::from_millis(20)).await;
        }
        m.unlocked.set(true);
        m.workspace.set_child(Some(&m.content));
        m.window.set_opacity(0.01);
        m.window.present();
        let s = &m.sessions;
        // A same-named SSH tab must stay independent of local shells.
        let remote = s.insert(&m, Target::Ssh("Terminal".into()), None);
        remote.local_child();
        s.update();
        for _ in 0..200 {
            if remote.terminal.pty().is_some() {
                break;
            }
            glib::timeout_future(Duration::from_millis(15)).await;
        }
        let remote_pty = remote.terminal.pty().unwrap();
        m.chrome.vault.emit_clicked();
        let mut shells = Vec::new();
        for (i, name) in ["Terminal", "Terminal 2", "Terminal 3"].iter().enumerate() {
            if i == 0 {
                m.hosts.terminal.emit_clicked();
            } else {
                s.new_terminal_button.emit_clicked();
            }
            assert_eq!(s.book.n_pages(), 2 + i as u32);
            let tab = s.current().unwrap();
            let switch = tab.title.first_child().unwrap();
            assert_eq!(switch.tooltip_text().as_deref(), Some(*name));
            let shell = s.active().unwrap();
            assert!(shell.is_local());
            assert_eq!(tab.id, shell.id);
            assert!(shell.terminal.is_focus());
            assert!(shells.iter().all(|p: &Rc<Pane>| p.id != shell.id));
            shells.push(shell);
        }
        for _ in 0..200 {
            if shells.iter().all(|p| p.state.get() == State::Connected) {
                break;
            }
            glib::timeout_future(Duration::from_millis(15)).await;
        }
        for (i, shell) in shells.iter().enumerate() {
            assert!(shell.state.get() == State::Connected);
            let pty = shell.terminal.pty().unwrap();
            assert_ne!(pty, remote_pty);
            assert!(
                shells[..i]
                    .iter()
                    .all(|p| p.terminal.pty().as_ref() != Some(&pty))
            );
        }
        // A successful spawn precedes the shell's interactive input setup.
        for _ in 0..200 {
            if shells[2]
                .terminal
                .text_format(vte4::Format::Text)
                .is_some_and(|text| !text.trim().is_empty())
            {
                break;
            }
            glib::timeout_future(Duration::from_millis(15)).await;
        }
        shells[2].terminal.feed_child(b"exit\r");
        for _ in 0..200 {
            if !shells[2].state.get().live() {
                break;
            }
            glib::timeout_future(Duration::from_millis(15)).await;
        }
        assert!(!shells[2].state.get().live());
        assert!(
            shells[..2]
                .iter()
                .all(|p| p.state.get() == State::Connected)
        );
        assert_eq!(remote.terminal.pty(), Some(remote_pty));
        while let Some(tab) = s.current() {
            s.remove(&m, tab, None);
        }
        for _ in 0..200 {
            if s.retiring.borrow().is_empty() {
                break;
            }
            glib::timeout_future(Duration::from_millis(20)).await;
        }
        assert!(s.retiring.borrow().is_empty());
        m.window.destroy();
    });
}

#[cfg(test)]
#[test]
#[ignore = "requires a GTK display and an isolated SSH Manager test home"]
fn hidden_pty_survives_lock_and_reports_transport_loss() {
    use std::time::Duration;
    assert_eq!(
        std::env::var("HOME").unwrap(),
        std::env::var("ARCH_SSH_GUI_FIXTURE").unwrap()
    );
    gtk::init().unwrap();
    let app = gtk::Application::new(None::<&str>, gio::ApplicationFlags::NON_UNIQUE);
    app.register(gio::Cancellable::NONE).unwrap();
    glib::MainContext::default().block_on(async {
        let m = Manager::new(&app, Route::Sessions);
        while m.is_busy() {
            glib::timeout_future(Duration::from_millis(20)).await;
        }
        m.unlocked.set(true);
        m.workspace.set_child(Some(&m.content));
        let s = &m.sessions;
        let first = s.insert(&m, Target::Ssh("first".into()), None);
        first.test_child(
            State::Connecting,
            &["/bin/sh", "-c", "echo background-output; exit 255"],
        );
        let other = s.insert(&m, Target::Ssh("other".into()), None);
        other.local_child();
        let _published = first.publish_control();
        // No main-context iteration between publishing the socket and lock.
        m.lock();
        assert_eq!(first.state.get().label(), "Connected");
        assert_eq!(s.count(), 2);
        assert!(!m.unlocked.get());
        s.open(&m, "blocked".into(), None);
        assert_eq!(s.book.n_pages(), 2);
        for _ in 0..250 {
            glib::timeout_future(Duration::from_millis(20)).await;
            if !first.state.get().live() && !m.is_busy() {
                break;
            }
        }
        assert_eq!(first.state.get().label(), "Connection lost");
        assert!(
            first
                .terminal
                .text_format(vte4::Format::Text)
                .unwrap()
                .contains("background-output")
        );
        assert_eq!(s.state.text(), "Connected");
        assert_eq!(s.count(), 1);
        assert!(other.terminal.pty().is_some());
        s.book.set_current_page(Some(0));
        s.update();
        assert!(s.reconnect.get_visible());
        assert!(!s.disconnect.get_visible());
        s.reconnect.emit_clicked();
        assert_eq!(first.state.get().label(), "Connection lost");
        other.stop();
        for _ in 0..100 {
            glib::timeout_future(Duration::from_millis(20)).await;
            if s.count() == 0 {
                break;
            }
        }
        assert_eq!(other.state.get().label(), "Disconnected");
        m.window.destroy();
    });
}
