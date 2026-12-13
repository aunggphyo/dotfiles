//! Retained sound controls and detail page inside the existing layer surface.
use super::{DeviceSelector, quick_symbol, system};
use crate::notify::{
    segmented::SegmentedControl,
    sound::{EVENTS, Preferences, Sounds},
};
use gtk4::{
    Box as Row, Button, Label,
    Orientation::{Horizontal, Vertical},
    gio,
    prelude::*,
};
use std::{cell::Cell, rc::Rc};

pub(in crate::notify) struct Controls {
    pub engine: Rc<Sounds>,
    pub section: Row,
    pub selectors: Vec<Rc<DeviceSelector>>,
    pub(super) owner: std::cell::OnceCell<std::rc::Weak<super::QuickSettings>>,
    stack: gtk4::Stack,
    switch: gtk4::Switch,
    volume: SegmentedControl,
    percent: Label,
    slider: Row,
    actions: Row,
    syncing: Cell<bool>,
    applied: std::cell::RefCell<Option<Preferences>>,
}
fn icon(name: &str, tip: &str) -> Button {
    let button = Button::new();
    button.add_css_class("quick-system-monitor");
    button.set_tooltip_text(Some(tip));
    button.update_property(&[gtk4::accessible::Property::Label(tip)]);
    button.set_child(Some(&gtk4::Image::from_icon_name(crate::icons::symbolic(
        name,
    ))));
    button
}
fn title(text: &str) -> Label {
    let label = Label::new(Some(text));
    label.set_xalign(0.);
    label.set_hexpand(true);
    label.set_single_line_mode(true);
    label
}
fn choice(name: &str) -> Rc<DeviceSelector> {
    let s = DeviceSelector::compact(name);
    s.label.set_max_width_chars(1);
    s.button.set_hexpand(true);
    s
}
fn separator() -> gtk4::Separator {
    gtk4::Separator::new(Horizontal)
}
impl Controls {
    pub fn new(stack: &gtk4::Stack, window: &gtk4::Window) -> Rc<Self> {
        let engine = Rc::new(Sounds::default());
        let section = Row::new(Vertical, 6);
        section.add_css_class("quick-content");
        let head = Row::new(Horizontal, 6);
        head.append(&title("Notification Sound"));
        let switch = system::switch("Notification Sound");
        switch.set_valign(gtk4::Align::Center);
        head.append(&switch);
        section.append(&head);
        let slider = Row::new(Horizontal, 6);
        slider.add_css_class("quick-control-row");
        let bell = Label::new(Some(crate::icons::glyph("bell")));
        bell.add_css_class("hardware-icon");
        slider.append(&bell);
        let volume = SegmentedControl::new(true, 0., 100.);
        volume
            .widget
            .update_property(&[gtk4::accessible::Property::Label(
                "Notification sound volume",
            )]);
        slider.append(&volume.widget);
        let percent = Label::new(None);
        percent.add_css_class("percentage");
        percent.set_width_request(36);
        percent.set_xalign(1.);
        slider.append(&percent);
        section.append(&slider);
        let actions = Row::new(Horizontal, 6);
        let music = quick_symbol("music-2", 18);
        music.set_width_request(20);
        actions.append(&music);
        let theme = choice("Sound theme");
        actions.append(&theme.button);
        let preview = icon("play", "Preview Sound");
        actions.append(&preview);
        let customize = Button::new();
        customize.add_css_class("quick-system-monitor");
        customize.set_child(Some(&quick_symbol("settings-2", 16)));
        customize.set_tooltip_text(Some("Customize Sounds"));
        customize.update_property(&[gtk4::accessible::Property::Label("Customize Sounds")]);
        actions.append(&customize);
        section.append(&actions);

        let detail = Row::new(Vertical, 0);
        detail.add_css_class("quick-settings");
        let bar = Row::new(Horizontal, 8);
        bar.add_css_class("quick-header");
        let back = icon("arrow-left", "Back");
        bar.append(&back);
        bar.append(&title("Notification Sounds"));
        detail.append(&bar);
        detail.append(&separator());
        let groups = Row::new(Vertical, 0);
        groups.add_css_class("quick-settings");
        let mut list = Row::new(Vertical, 8);
        groups.append(&list);
        list.add_css_class("quick-content");
        let scroll = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .vscrollbar_policy(gtk4::PolicyType::Automatic)
            .overlay_scrolling(true)
            .vexpand(true)
            .child(&groups)
            .build();
        detail.append(&scroll);
        detail.append(&separator());
        let footer = Row::new(Horizontal, 0);
        footer.add_css_class("quick-header");
        let reset = Button::with_label("Reset to Default");
        reset.set_hexpand(true);
        footer.append(&reset);
        detail.append(&footer);
        stack.add_named(&detail, Some("sounds"));
        let mut selectors = vec![theme.clone()];
        let mut plays = Vec::new();
        for (i, (_, name, _, _)) in EVENTS.iter().enumerate() {
            if i == 10 {
                groups.append(&separator());
                list = Row::new(Vertical, 8);
                list.add_css_class("quick-content");
                groups.append(&list);
            }
            let row = Row::new(Horizontal, 6);
            let label = title(name);
            label.set_hexpand(false);
            label.set_width_request(153);
            row.append(&label);
            let s = choice(name);
            row.append(&s.button);
            let play = icon("play", &format!("Preview {name}"));
            row.append(&play);
            plays.push(play);
            selectors.push(s);
            list.append(&row);
        }
        let ui = Rc::new(Self {
            owner: Default::default(),
            engine,
            section,
            selectors,
            stack: stack.clone(),
            switch,
            volume,
            percent,
            slider,
            actions,
            syncing: Cell::default(),
            applied: Default::default(),
        });
        let weak = Rc::downgrade(&ui);
        ui.switch.connect_active_notify(move |s| {
            if let Some(ui) = weak.upgrade()
                && !ui.syncing.get()
            {
                ui.change(|p| p.enabled = s.is_active())
            }
        });
        let weak = Rc::downgrade(&ui);
        ui.volume.connect_value_changed(move |v| {
            if let Some(ui) = weak.upgrade()
                && !ui.syncing.get()
            {
                ui.change(|p| p.volume = crate::notify::segmented::snap(v.value(), 100.))
            }
        });
        let mut themes = vec!["Minimal".to_string()];
        if ui.engine.system {
            themes.push("System".into());
        }
        themes.extend(["Custom".into(), "Silent".into()]);
        let weak = Rc::downgrade(&ui);
        theme.set_choices(&themes, move |s| {
            if let Some(ui) = weak.upgrade() {
                ui.selectors[0].close();
                ui.change(|p| p.theme = s.to_ascii_lowercase())
            }
        });
        let weak = Rc::downgrade(&ui);
        preview.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.engine.preview("notification")
            }
        });
        let weak = Rc::downgrade(&ui);
        customize.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.navigate("sounds")
            }
        });
        let weak = Rc::downgrade(&ui);
        back.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.navigate("main")
            }
        });
        let weak = Rc::downgrade(&ui);
        reset.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.change(|p| *p = Preferences::default())
            }
        });
        let mut choices: Vec<String> = EVENTS[..10].iter().map(|e| e.2.into()).collect();
        choices.extend([
            "Silent".into(),
            "Theme Default".into(),
            "Choose File…".into(),
        ]);
        for (i, play) in plays.into_iter().enumerate() {
            let key = EVENTS[i].0;
            let weak = Rc::downgrade(&ui);
            play.connect_clicked(move |_| {
                if let Some(ui) = weak.upgrade() {
                    ui.engine.preview(key)
                }
            });
            let weak = Rc::downgrade(&ui);
            let parent = window.downgrade();
            ui.selectors[i + 1].set_choices(&choices, move |name| {
                let Some(ui) = weak.upgrade() else { return };
                ui.selectors[i + 1].close();
                if name == "Choose File…" {
                    let Some(window) = parent.upgrade() else {
                        return;
                    };
                    let dialog = gtk4::FileDialog::builder().title("Choose Sound").build();
                    let filter = gtk4::FileFilter::new();
                    filter.set_name(Some("WAV or OGG"));
                    for ext in ["wav", "ogg", "oga"] {
                        filter.add_suffix(ext);
                    }
                    let filters = gio::ListStore::new::<gtk4::FileFilter>();
                    filters.append(&filter);
                    dialog.set_filters(Some(&filters));
                    let weak = Rc::downgrade(&ui);
                    let previous = ui.engine.prefs.borrow().overrides.get(key).cloned();
                    ui.file_picker(true);

                    dialog.open(Some(&window), gio::Cancellable::NONE, move |result| {
                        let Some(ui) = weak.upgrade() else { return };
                        ui.file_picker(false);
                        let unchanged =
                            ui.engine.prefs.borrow().overrides.get(key) == previous.as_ref();
                        if unchanged
                            && let Ok(file) = result
                            && let Some(path) = file.path()
                        {
                            ui.change(|p| {
                                p.overrides
                                    .insert(key.into(), path.to_string_lossy().into_owned());
                            });
                        }
                    });
                } else {
                    ui.change(|p| {
                        if name == "Theme Default" {
                            p.overrides.remove(key);
                        } else {
                            let value = EVENTS[..10]
                                .iter()
                                .find(|e| e.2 == name)
                                .map_or("silent", |e| e.0);
                            p.overrides.insert(key.into(), value.into());
                        }
                    });
                }
            });
        }
        ui.sync();
        ui
    }
    // The layer-shell grab and click catchers would otherwise cover the native chooser.
    fn file_picker(&self, open: bool) {
        use gtk4_layer_shell::{KeyboardMode, LayerShell};
        let Some(q) = self.owner.get().and_then(std::rc::Weak::upgrade) else {
            return;
        };
        q.window.set_keyboard_mode(if open {
            KeyboardMode::None
        } else {
            KeyboardMode::Exclusive
        });
        q.window.set_opacity(if open { 0. } else { 1. });
        for layer in q
            .backdrops
            .borrow()
            .iter()
            .chain(std::iter::once(&q.window))
        {
            super::backdrop_input(layer, !open);
        }
    }
    fn change(&self, f: impl FnOnce(&mut Preferences)) {
        self.engine.set(f);
        self.sync();
    }
    fn navigate(&self, name: &str) {
        for selector in &self.selectors {
            selector.close();
        }
        self.stack
            .set_transition_duration(if crate::notify::motion::motion_enabled(&self.stack) {
                150
            } else {
                0
            });
        self.stack.set_visible_child_name(name);
    }
    pub fn back(&self) -> bool {
        if self.stack.visible_child_name().as_deref() == Some("sounds") {
            self.navigate("main");
            true
        } else {
            false
        }
    }
    pub fn sync(&self) {
        let p = self.engine.prefs.borrow().clone();
        let old = self.applied.replace(Some(p.clone()));
        self.syncing.set(true);
        if old.as_ref().is_none_or(|o| o.enabled != p.enabled) {
            self.switch.set_active(p.enabled);
            self.actions.set_sensitive(p.enabled);
            self.slider.set_sensitive(p.enabled);
            if !p.enabled {
                self.back();
                for s in &self.selectors {
                    s.close();
                }
            }
        }
        if old.as_ref().is_none_or(|o| o.volume != p.volume) {
            self.volume.set_value(p.volume as f64);
            self.percent.set_text(&format!("{}%", p.volume));
        }
        if old.as_ref().is_none_or(|o| o.theme != p.theme) {
            self.selectors[0].show_choice(match p.theme.as_str() {
                "system" => "System",
                "custom" => "Custom",
                "silent" => "Silent",
                _ => "Minimal",
            });
        }
        for (i, (key, _, default, _)) in EVENTS.iter().enumerate() {
            let choice = p.overrides.get(*key);
            if old
                .as_ref()
                .is_some_and(|o| o.overrides.get(*key) == choice && o.theme == p.theme)
            {
                continue;
            }
            let label = match choice {
                None if p.theme == "silent" => "Silent",
                None if p.theme == "minimal" => default,
                None => "Theme Default",
                Some(v) if v == "silent" => "Silent",
                Some(v) => EVENTS
                    .iter()
                    .find(|e| e.0 == v)
                    .map(|e| e.2)
                    .or_else(|| std::path::Path::new(v).file_name()?.to_str())
                    .unwrap_or(default),
            };
            self.selectors[i + 1].show_choice(label);
        }
        self.syncing.set(false);
    }
}
