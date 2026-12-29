//! Compact Quick Settings surfaces and shared anchored device selectors.
mod sounds;
mod system;

use super::motion::{MotionBin, TOKENS, backdrop_input};
use super::popup::Anchor;
use crate::common::{Result, fail};
use gtk4::{gdk, gio, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    process::Command,
    rc::Rc,
};

fn pactl(args: &[&str]) -> Result<String> {
    let out = Command::new("pactl")
        .env("LC_ALL", "C")
        .args(args)
        .output()?;
    if !out.status.success() {
        return fail(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    Ok(String::from_utf8(out.stdout)?.trim().into())
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Device {
    name: String,
    description: String,
    icon: &'static str,
}
fn devices(value: &Value, input: bool) -> Vec<Device> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| {
            let name = v["name"].as_str()?;
            // Monitor sources capture playback rather than microphone input.
            if input
                && (name.ends_with(".monitor")
                    || v["monitor_of_sink"]
                        .as_u64()
                        .is_some_and(|n| n != u64::from(u32::MAX)))
            {
                return None;
            }
            let props = &v["properties"];
            let icon = match (
                props["device.bus"].as_str(),
                props["device.api"].as_str(),
                props["device.form_factor"].as_str(),
                input,
            ) {
                (Some("bluetooth"), _, _, _) | (_, Some("bluez5"), _, _) => {
                    crate::icons::glyph("bluetooth")
                }
                (Some("usb"), _, _, _) => crate::icons::glyph("usb"),
                (_, _, _, true) => crate::icons::glyph("mic"),
                (_, _, Some("headphone" | "headset"), _) => crate::icons::glyph("headphones"),
                _ if name.contains("hdmi") => crate::icons::glyph("monitor"),
                _ => crate::icons::glyph("speaker"),
            };
            Some(Device {
                name: name.into(),
                description: v["description"].as_str().unwrap_or(name).into(),
                icon,
            })
        })
        .collect()
}

type ChoiceCallback = Rc<dyn Fn(String)>;

pub(super) struct DeviceSelector {
    pub button: gtk4::ToggleButton,
    pub menu: MotionBin,
    open_above: Cell<bool>,
    pub list: gtk4::ListBox,
    scroll: gtk4::ScrolledWindow,
    label: gtk4::Label,
    icon: gtk4::Label,
    input: bool,
    busy: Cell<bool>,
    rows: RefCell<Vec<(String, gtk4::ListBoxRow, gtk4::Label)>>,
    selecting: Cell<bool>,
    pending_selection: RefCell<Option<String>>,
    revision: Cell<u64>,
    choose: RefCell<Option<ChoiceCallback>>,
    state: RefCell<Option<(String, Vec<Device>)>>,
}
impl DeviceSelector {
    fn new(input: bool) -> Rc<Self> {
        let (title, icon) = if input {
            ("Microphone device", "mic")
        } else {
            ("Output device", "speaker")
        };
        Self::build(input, title, Some(crate::icons::glyph(icon)))
    }

    pub fn compact(title: &str) -> Rc<Self> {
        Self::build(false, title, None)
    }

    fn build(input: bool, title: &str, symbol: Option<&str>) -> Rc<Self> {
        let button = gtk4::ToggleButton::new();
        button.add_css_class("device-selector");
        button.update_property(&[gtk4::accessible::Property::Label(title)]);
        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let icon = gtk4::Label::new(symbol);
        let label = gtk4::Label::new(Some("Unavailable"));
        label.set_hexpand(true);
        label.set_max_width_chars(1);
        label.set_xalign(0.0);
        label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        if symbol.is_some() {
            row.append(&icon);
        } else {
            label.set_max_width_chars(-1);
        }
        row.append(&label);
        row.append(&quick_symbol("chevron-down", 11));
        button.set_child(Some(&row));
        let menu = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        menu.add_css_class("quick-device-menu");
        let list = gtk4::ListBox::new();
        list.set_selection_mode(gtk4::SelectionMode::Single);
        list.set_activate_on_single_click(true);
        let scroll = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .vscrollbar_policy(gtk4::PolicyType::Automatic)
            .max_content_height(224)
            .propagate_natural_height(true)
            .child(&list)
            .build();
        menu.append(&scroll);
        let menu = MotionBin::new(&menu);
        menu.set_halign(gtk4::Align::Start);
        menu.set_valign(gtk4::Align::Start);
        menu.set_visible(false);
        let selector = Rc::new(Self {
            button,
            menu,
            list,
            scroll,
            open_above: Cell::new(false),
            label,
            icon,
            input,
            busy: Cell::new(false),
            rows: RefCell::default(),
            selecting: Cell::new(false),
            pending_selection: RefCell::default(),
            revision: Cell::new(0),
            choose: RefCell::default(),
            state: RefCell::default(),
        });
        let weak = Rc::downgrade(&selector);
        selector.list.connect_row_activated(move |_, row| {
            let Some(s) = weak.upgrade() else { return };
            let choose = s.choose.borrow().clone();
            if let Some(choose) = choose {
                if let Some(label) = row.child().and_downcast::<gtk4::Label>() {
                    choose(label.text().into());
                }
            } else {
                let name = s
                    .rows
                    .borrow()
                    .iter()
                    .find(|(_, widget, _)| widget == row)
                    .map(|(name, _, _)| name.clone());
                if let Some(name) = name {
                    s.close();
                    s.select(name);
                }
            }
        });
        selector
    }

    pub fn show_choice(&self, value: &str) {
        if self.label.text() == value
            && self
                .list
                .selected_row()
                .and_then(|row| row.child().and_downcast::<gtk4::Label>())
                .is_some_and(|label| label.text() == value)
        {
            return;
        }
        self.label.set_text(value);
        self.list.unselect_all();
        let mut row = self.list.first_child().and_downcast::<gtk4::ListBoxRow>();
        while let Some(item) = row {
            let active = item
                .child()
                .and_downcast::<gtk4::Label>()
                .is_some_and(|label| label.text() == value);
            if active {
                item.add_css_class("active");
                self.list.select_row(Some(&item));
            } else {
                item.remove_css_class("active");
            }
            row = item.next_sibling().and_downcast::<gtk4::ListBoxRow>();
        }
    }

    pub fn set_choices(&self, choices: &[String], on_select: impl Fn(String) + 'static) {
        // Identical labels may now refer to a different monitor or input method.
        self.choose.replace(Some(Rc::new(on_select)));
        let mut changed = false;
        for (index, choice) in choices.iter().enumerate() {
            if let Some(row) = self.list.row_at_index(index as i32) {
                if let Some(label) = row.child().and_downcast::<gtk4::Label>()
                    && label.text().as_str() != choice
                {
                    label.set_text(choice);
                    changed = true;
                }
            } else {
                let row = gtk4::ListBoxRow::new();
                let label = gtk4::Label::new(Some(choice));
                label.set_xalign(0.0);
                row.set_child(Some(&label));
                self.list.append(&row);
                changed = true;
            }
        }
        while let Some(row) = self.list.row_at_index(choices.len() as i32) {
            self.list.remove(&row);
            changed = true;
        }
        if changed {
            // A reused row may now carry a different option.
            self.list.unselect_all();
        }
        if changed
            && self.menu.opened()
            && (choices.is_empty()
                || !self
                    .menu
                    .parent()
                    .and_downcast::<gtk4::Overlay>()
                    .is_some_and(|panel| self.place_menu(&panel, true)))
        {
            self.close();
        }
    }

    fn place_menu(&self, panel: &gtk4::Overlay, keep_side: bool) -> bool {
        let Some(anchor) = self.button.compute_bounds(panel) else {
            return false;
        };
        let padding = 10;
        let gap = 4;
        let width = anchor.width().round() as i32;
        let y = anchor.y().round() as i32;
        let bottom = (anchor.y() + anchor.height()).round() as i32;
        let below = panel.height() - bottom - gap;
        let above = y - gap;
        let height = self
            .list
            .measure(gtk4::Orientation::Vertical, width - padding)
            .1
            .min(224);
        let open_below = if keep_side {
            !self.open_above.get()
        } else {
            let near_bottom = self
                .button
                .root()
                .and_downcast::<gtk4::Window>()
                .is_some_and(|window| {
                    window.is_anchor(Edge::Bottom)
                        || window.monitor().is_some_and(|monitor| {
                            let bottom = window.margin(Edge::Top)
                                + window.height()
                                + TOKENS.popup_enter_offset;
                            monitor.geometry().height() - bottom <= padding
                        })
                });
            !(near_bottom && above >= padding + 20) && (below >= padding + height || below >= above)
        };
        let space = if open_below { below } else { above };
        if width <= padding || space <= padding {
            return false;
        }
        let visible_height = height.min(space - padding).max(1);
        self.open_above.set(!open_below);
        self.scroll.set_max_content_height(visible_height);
        self.menu.set_width_request(width);
        self.menu.set_margin_start(anchor.x().round() as i32);
        self.menu.resize_dropdown(
            visible_height + padding,
            if open_below { bottom + gap } else { y - gap },
            !open_below,
        );
        true
    }
    pub fn close(&self) {
        self.button.set_active(false);
        self.menu.dropdown(false, self.open_above.get());
    }
    fn select(self: &Rc<Self>, name: String) {
        self.pending_selection.replace(Some(name));
        if self.selecting.replace(true) {
            return;
        }
        let s = self.clone();
        glib::spawn_future_local(async move {
            loop {
                let Some(name) = s.pending_selection.borrow_mut().take() else {
                    break;
                };
                let input = s.input;
                let result = gio::spawn_blocking(move || {
                    select_device(input, &name).map_err(|e| e.to_string())
                })
                .await;
                if let Ok(Err(error)) = result {
                    s.button.set_tooltip_text(Some(&error));
                }
                s.refresh();
            }
            s.selecting.set(false);
        });
    }
    pub fn refresh(self: &Rc<Self>) {
        self.revision.set(self.revision.get().wrapping_add(1));
        if self.busy.replace(true) {
            return;
        }
        let s = self.clone();
        glib::spawn_future_local(async move {
            loop {
                let revision = s.revision.get();
                let input = s.input;
                let result = gio::spawn_blocking(move || -> std::result::Result<_, String> {
                    let get = || -> Result<_> {
                        let selected = pactl(&[if input {
                            "get-default-source"
                        } else {
                            "get-default-sink"
                        }])?;
                        let all: Value = serde_json::from_str(&pactl(&[
                            "--format=json",
                            "list",
                            if input { "sources" } else { "sinks" },
                        ])?)?;
                        Ok((selected, devices(&all, input)))
                    };
                    get().map_err(|e| e.to_string())
                })
                .await;
                if revision != s.revision.get() {
                    continue;
                }
                if let Ok(Ok(state)) = &result
                    && s.state.borrow().as_ref() == Some(state)
                {
                    break;
                }
                match result {
                    Ok(Ok((selected, devices))) => {
                        let current = devices.iter().find(|d| d.name == selected);
                        s.label
                            .set_text(current.map_or("Unavailable", |d| &d.description));
                        if let Some(d) = current {
                            s.icon.set_text(d.icon);
                        }
                        s.button.set_sensitive(!devices.is_empty());
                        s.button
                            .set_tooltip_text(current.map(|d| d.description.as_str()));
                        let previous = s.state.borrow().clone();
                        // Selection-only changes keep every delegate and signal connection.
                        let topology_changed =
                            previous.as_ref().is_none_or(|(_, old)| old != &devices);
                        if topology_changed {
                            // Reconcile by device name, retaining unaffected rows on hotplug.
                            let mut rows = s.rows.borrow_mut();
                            rows.retain(|(name, row, _)| {
                                let keep = devices.iter().any(|d| &d.name == name);
                                if !keep {
                                    s.list.remove(row);
                                }
                                keep
                            });
                            for (index, device) in devices.iter().enumerate() {
                                if let Some(position) =
                                    rows.iter().position(|(name, _, _)| name == &device.name)
                                {
                                    let (_, row, _) = &rows[position];
                                    row.set_tooltip_text(Some(&device.description));
                                    if let Some(content) = row.child().and_downcast::<gtk4::Box>() {
                                        content
                                            .first_child()
                                            .and_downcast::<gtk4::Label>()
                                            .unwrap()
                                            .set_text(device.icon);
                                        content
                                            .first_child()
                                            .unwrap()
                                            .next_sibling()
                                            .and_downcast::<gtk4::Label>()
                                            .unwrap()
                                            .set_text(&device.description);
                                    }
                                    if position != index {
                                        let entry = rows.remove(position);
                                        s.list.remove(&entry.1);
                                        s.list.insert(&entry.1, index as i32);
                                        rows.insert(index, entry);
                                    }
                                    continue;
                                }
                                let row = gtk4::ListBoxRow::new();
                                let content = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                                let name = gtk4::Label::new(Some(&device.description));
                                name.set_xalign(0.0);
                                name.set_hexpand(true);
                                name.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                                // Prevent long names from imposing a natural popup width.
                                name.set_max_width_chars(1);
                                content.append(&gtk4::Label::new(Some(device.icon)));
                                content.append(&name);
                                let check = gtk4::Label::new(None);
                                content.append(&check);
                                if selected == device.name {
                                    row.add_css_class("active");
                                }
                                row.set_child(Some(&content));
                                row.set_tooltip_text(Some(&device.description));
                                s.list.insert(&row, index as i32);
                                rows.insert(index, (device.name.clone(), row.clone(), check));
                                if selected == device.name {
                                    s.list.select_row(Some(&row));
                                }
                            }
                        }
                        for (name, row, check) in s.rows.borrow().iter() {
                            let active = name == &selected;
                            check.set_text(if active {
                                crate::icons::glyph("check")
                            } else {
                                ""
                            });
                            if active {
                                row.add_css_class("active");
                                s.list.select_row(Some(row));
                            } else {
                                row.remove_css_class("active");
                            }
                        }
                        s.state.replace(Some((selected, devices)));
                        if topology_changed
                            && s.menu.opened()
                            && let Some(panel) = s.menu.parent().and_downcast::<gtk4::Overlay>()
                            && !s.place_menu(&panel, true)
                        {
                            s.close();
                        }
                    }
                    _ => {
                        // Preserve the last usable snapshot during a backend reconnect.
                        if s.state.borrow().is_none() {
                            s.label.set_text("Audio unavailable");
                            s.button.set_sensitive(false);
                        }
                    }
                }
                break;
            }
            s.busy.set(false);
        });
    }
}

fn select_device(input: bool, name: &str) -> Result<()> {
    select_device_with(input, name, pactl)
}
fn select_device_with(
    input: bool,
    name: &str,
    mut run: impl FnMut(&[&str]) -> Result<String>,
) -> Result<()> {
    run(&[
        if input {
            "set-default-source"
        } else {
            "set-default-sink"
        },
        name,
    ])?;
    let streams: Value = serde_json::from_str(&run(&[
        "--format=json",
        "list",
        if input {
            "source-outputs"
        } else {
            "sink-inputs"
        },
    ])?)?;
    for stream in streams.as_array().into_iter().flatten() {
        if let Some(index) = stream["index"].as_u64() {
            // Some streams (e.g. fixed monitor captures) cannot be moved.
            let _ = run(&[
                if input {
                    "move-source-output"
                } else {
                    "move-sink-input"
                },
                &index.to_string(),
                name,
            ]);
        }
    }
    Ok(())
}

pub(super) struct QuickSettings {
    tooltip_guard: Rc<RefCell<Option<crate::waybar::tooltips::Guard>>>,
    pub window: gtk4::Window,
    pub content: gtk4::Box,
    pub backlights: gtk4::Box,
    pub sounds: Rc<sounds::Controls>,
    pub output: Rc<DeviceSelector>,
    pub input: Rc<DeviceSelector>,
    system: Rc<system::SystemControls>,
    main_scroll: gtk4::ScrolledWindow,
    rows: [(gtk4::Box, gtk4::Separator); 4],
    languages: gtk4::Box,
    language_busy: Cell<bool>,
    language_revision: Cell<u64>,
    language_state: RefCell<Option<LanguageState>>,
    backdrops: RefCell<Vec<gtk4::Window>>,
    motion: MotionBin,
    open_revision: Cell<u64>,
    events: RefCell<Option<gio::SocketConnection>>,
    events_connecting: Cell<bool>,
    focused_output: RefCell<String>,
    monitor_geometry: RefCell<Option<(gdk::Monitor, glib::SignalHandlerId)>>,
    pub on_foreign_popup: RefCell<Option<Rc<dyn Fn()>>>,
}
pub(super) fn quick_symbol(name: &str, size: i32) -> gtk4::Image {
    let image = gtk4::Image::new();
    image.set_pixel_size(size);
    image.set_valign(gtk4::Align::Center);
    if let Some(css) = super::model::css_path() {
        let file = gio::File::for_path(
            css.with_file_name("icons")
                .join(format!("lucide-{name}-symbolic.svg")),
        );
        if !file.query_exists(gio::Cancellable::NONE) {
            image.set_icon_name(Some(crate::icons::symbolic(name)));
            return image;
        }
        // Load this exact SVG so GTK cannot substitute a themed system icon.
        let load = move |image: &gtk4::Image| {
            let paintable = gtk4::IconPaintable::for_file(&file, size, image.scale_factor());
            image.set_paintable(Some(&paintable));
        };
        load(&image);
        image.connect_scale_factor_notify(load);
    }
    image
}

pub(super) fn hardware_section(
    name: &str,
    icon: &impl IsA<gtk4::Widget>,
    scale: &super::segmented::SegmentedControl,
) -> (gtk4::Box, gtk4::Label) {
    let section = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    let heading = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    let label = gtk4::Label::new(Some(name));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    heading.append(&label);
    let percent = gtk4::Label::new(None);
    percent.add_css_class("percentage");
    percent.set_width_request(36);
    percent.set_xalign(1.0);
    heading.append(&percent);
    section.append(&heading);

    let controls = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    controls.add_css_class("quick-control-row");
    controls.append(icon);
    scale
        .widget
        .update_property(&[gtk4::accessible::Property::Label(name)]);
    controls.append(&scale.widget);
    section.append(&controls);
    (section, percent)
}

// Each grid cell keeps the original panel width, including quick-content padding.
const COLUMN_WIDTH: i32 = 350;

fn column(title: &str, controls: &gtk4::Box) -> gtk4::Box {
    let column = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    column.set_valign(gtk4::Align::Start);
    let heading = gtk4::Label::new(Some(title));
    heading.set_xalign(0.);
    heading.add_css_class("quick-system-row");
    column.append(&heading);
    column.append(controls);
    column
}

impl QuickSettings {
    pub(super) fn fit_width(&self, screen: i32, left: Option<i32>) {
        let inset = crate::waybar::popup::INSET;
        let available = (screen - 2 * inset).max(1);
        let wide = available >= 2 * COLUMN_WIDTH;
        let width = if wide {
            2 * COLUMN_WIDTH
        } else {
            available.min(COLUMN_WIDTH)
        };
        // A menu is positioned relative to its anchor in the previous layout.
        if self.main_scroll.min_content_width() != width {
            for selector in self.selectors() {
                selector.close();
            }
        }
        for (row, divider) in &self.rows {
            divider.set_visible(wide);
            row.set_orientation(if wide {
                gtk4::Orientation::Horizontal
            } else {
                gtk4::Orientation::Vertical
            });
            row.set_homogeneous(wide);
        }
        self.main_scroll.set_min_content_width(width);
        if let Some(left) = left {
            self.window
                .set_margin(Edge::Left, left.clamp(0, (screen - width - inset).max(0)));
        }
    }

    pub fn new(app: &gtk4::Application) -> Rc<Self> {
        let window = gtk4::Window::builder()
            .application(app)
            .decorated(false)
            .resizable(false)
            .build();
        let tooltip_guard = Rc::new(RefCell::new(None));
        let release = tooltip_guard.clone();
        window.connect_hide(move |_| {
            release.borrow_mut().take();
        });
        window.add_css_class("arch-notify-surface");
        window.init_layer_shell();
        window.set_namespace(Some("nox-quick-settings"));
        window.set_layer(Layer::Overlay);
        window.set_keyboard_mode(KeyboardMode::Exclusive);
        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        root.set_width_request(COLUMN_WIDTH);
        root.add_css_class("quick-settings");
        let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        header.add_css_class("quick-header");
        let title = gtk4::Label::new(Some("Quick Settings"));
        title.set_hexpand(true);
        title.set_xalign(0.0);
        let update = gtk4::Button::with_label(crate::icons::glyph("download"));
        update.set_widget_name("quick-update-dotfiles");
        update.add_css_class("quick-system-monitor");
        update.set_tooltip_text(Some("Update Dotfiles"));
        update.update_property(&[gtk4::accessible::Property::Label("Update Dotfiles")]);
        header.append(&title);
        header.append(&update);
        let header_row = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        header_row.append(&header);
        let language_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        language_row.add_css_class("quick-language-row");
        language_row.append(&quick_symbol("languages", 18));
        let title = gtk4::Label::new(Some("Language"));
        title.set_hexpand(true);
        title.set_xalign(0.0);
        title.set_valign(gtk4::Align::Center);
        language_row.append(&title);
        let languages = gtk4::Box::new(gtk4::Orientation::Horizontal, 2);
        languages.set_homogeneous(true);
        languages.add_css_class("quick-languages");
        languages.set_valign(gtk4::Align::Center);
        language_row.append(&languages);
        header_row.append(&language_row);
        let stack = gtk4::Stack::new();
        stack.set_transition_type(gtk4::StackTransitionType::Crossfade);
        stack.set_hhomogeneous(true);
        stack.set_vhomogeneous(true);
        let main_scroll = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Automatic)
            .propagate_natural_height(true)
            .child(&root)
            .build();
        stack.add_named(&main_scroll, Some("main"));
        let sounds = sounds::Controls::new(&stack, &window);
        let system = system::SystemControls::new();
        let columns = gtk4::Box::new(gtk4::Orientation::Vertical, 0);

        let audio = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        audio.add_css_class("quick-content");
        let content = gtk4::Box::new(gtk4::Orientation::Vertical, audio.spacing());
        audio.append(&content);
        audio.append(&sounds.section);
        columns.append(&column("Audio", &audio));

        let backlights = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        backlights.add_css_class("quick-content");
        system.display.prepend(&backlights);
        columns.append(&column("Display", &system.display));

        // Keep the center line out of the column measurements. Each segment
        // fills its row, leaving the junction pixel to the horizontal separator.
        let grid_row = |row: gtk4::Box| {
            let layer = gtk4::Overlay::new();
            layer.set_child(Some(&row));
            let divider = gtk4::Separator::new(gtk4::Orientation::Vertical);
            divider.set_halign(gtk4::Align::Center);
            divider.set_can_target(false);
            layer.add_overlay(&divider);
            root.append(&layer);
            (row, divider)
        };
        let header = grid_row(header_row);
        root.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
        let main = grid_row(columns);
        root.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
        let rows = [
            header,
            main,
            grid_row(system.appearance_controls.clone()),
            grid_row(system.appearance_sliders.clone()),
        ];
        let overlay = gtk4::Overlay::new();
        overlay.set_child(Some(&stack));
        let motion = MotionBin::new(&overlay);
        window.set_child(Some(&motion));
        let output = DeviceSelector::new(false);
        let input = DeviceSelector::new(true);
        for selector in [&output, &input, &system.scale, &system.rate]
            .into_iter()
            .chain(&sounds.selectors)
        {
            overlay.add_overlay(&selector.menu);
            overlay.set_measure_overlay(&selector.menu, false);
            overlay.set_clip_overlay(&selector.menu, true);
        }
        let q = Rc::new(Self {
            tooltip_guard,
            window,
            content,
            backlights,
            sounds,
            output,
            input,
            system,
            main_scroll,
            rows,
            languages,
            language_busy: Cell::new(false),
            language_revision: Cell::new(0),
            language_state: RefCell::default(),
            backdrops: RefCell::default(),
            motion,
            open_revision: Cell::new(0),
            events: RefCell::default(),
            events_connecting: Cell::new(false),
            focused_output: RefCell::default(),
            monitor_geometry: RefCell::default(),
            on_foreign_popup: RefCell::default(),
        });
        q.sounds.owner.set(Rc::downgrade(&q)).unwrap();
        q.system
            .sounds
            .set(Rc::downgrade(&q.sounds.engine))
            .unwrap();
        // Keep the dropdown inside the existing GTK surface. Opening it
        // needs neither a Wayland popup/grab nor a new audio query.
        for selector in q.selectors() {
            let weak = Rc::downgrade(selector);
            let settings = Rc::downgrade(&q);
            selector.button.connect_toggled(move |button| {
                let Some((s, q)) = weak.upgrade().zip(settings.upgrade()) else {
                    return;
                };
                if !button.is_active() {
                    s.menu.dropdown(false, s.open_above.get());
                    return;
                }
                for other in q.selectors() {
                    if !Rc::ptr_eq(other, &s) {
                        other.close();
                    }
                }
                if let Some(panel) = s.menu.parent().and_downcast::<gtk4::Overlay>()
                    && s.place_menu(&panel, false)
                {
                    s.menu.dropdown(true, s.open_above.get());
                    if let Some(row) = s.list.selected_row().or_else(|| s.list.row_at_index(0)) {
                        row.grab_focus();
                    }
                } else {
                    s.close();
                }
            });
        }
        let weak = Rc::downgrade(&q);
        let outside = gtk4::GestureClick::new();
        outside.set_button(0);
        outside.set_propagation_phase(gtk4::PropagationPhase::Capture);
        outside.connect_pressed(move |gesture, _, x, y| {
            let Some(q) = weak.upgrade() else { return };
            let Some(panel) = gesture.widget() else {
                return;
            };
            let point = gtk4::graphene::Point::new(x as f32, y as f32);
            for s in q.selectors() {
                if s.menu.opened()
                    && !s
                        .menu
                        .card_bounds(&panel)
                        .is_some_and(|r| r.contains_point(&point))
                    && !s
                        .button
                        .compute_bounds(&panel)
                        .is_some_and(|r| r.contains_point(&point))
                {
                    s.close();
                }
            }
        });
        overlay.add_controller(outside);
        let weak = Rc::downgrade(&q);
        update.connect_clicked(move |_| {
            if let Some(q) = weak.upgrade() {
                q.close();
                gio::spawn_blocking(|| {
                    let _ = crate::install::update::launch();
                });
            }
        });
        let weak = Rc::downgrade(&q);
        let keys = gtk4::EventControllerKey::new();
        keys.set_name(Some("quick-settings-keys"));
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                if let Some(q) = weak.upgrade()
                    && !q.dismiss_device_menu()
                    && !q.sounds.back()
                {
                    q.close();
                }
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        q.window.add_controller(keys);
        let weak = Rc::downgrade(&q);
        q.window.connect_hide(move |_| {
            if let Some(q) = weak.upgrade() {
                q.sounds.back();
                for backdrop in q.backdrops.borrow().iter() {
                    backdrop.set_visible(false);
                }
            }
        });
        q.watch_languages();
        let weak = Rc::downgrade(&q);
        WidgetExt::display(&q.window)
            .monitors()
            .connect_items_changed(move |_, _, _, _| {
                if let Some(q) = weak.upgrade() {
                    q.system.refresh_displays(true);
                }
            });
        q.output.refresh();
        q.input.refresh();
        q
    }
    pub fn append_keyboard_backlight(&self, brightness_group: &gtk4::Box) {
        self.system
            .append_keyboard_backlight(brightness_group, self.content.spacing());
    }

    fn selectors(&self) -> impl Iterator<Item = &Rc<DeviceSelector>> {
        [
            &self.output,
            &self.input,
            &self.system.scale,
            &self.system.rate,
        ]
        .into_iter()
        .chain(&self.sounds.selectors)
    }

    fn dismiss_device_menu(&self) -> bool {
        for selector in self.selectors() {
            if selector.menu.opened() {
                selector.close();
                selector.button.grab_focus();
                return true;
            }
        }
        false
    }
    pub fn is_open(&self) -> bool {
        self.motion.opened()
    }

    pub fn close(&self) {
        self.open_revision
            .set(self.open_revision.get().wrapping_add(1));
        for selector in self.selectors() {
            selector.close();
        }
        self.tooltip_guard.borrow_mut().take();
        self.motion
            .popup(&self.window, false, self.window.is_anchor(Edge::Bottom));
        for backdrop in self.backdrops.borrow().iter() {
            backdrop.set_visible(false);
        }
    }

    #[cfg(test)]
    pub fn toggle(self: &Rc<Self>, name: &str, top: i32, left: i32) {
        self.toggle_at(Anchor {
            screen: name.into(),
            distance: Some(top),
            left: Some(left),
            bottom: false,
        });
    }

    pub fn toggle_at(self: &Rc<Self>, anchor: Anchor) {
        let name = anchor.screen.as_str();
        if self.is_open() {
            self.close();
            return;
        }
        let display = WidgetExt::display(&self.window);
        let monitors: Vec<_> = display
            .monitors()
            .iter::<gdk::Monitor>()
            .flatten()
            .collect();
        let Some(monitor) = monitors
            .iter()
            .find(|m| m.connector().as_deref() == Some(name))
        else {
            return;
        };
        let revision = self.open_revision.get().wrapping_add(1);
        self.open_revision.set(revision);
        let monitor = monitor.clone();
        self.system.select_monitor(name);
        self.present(&monitor, monitors, anchor);
        let q = self.clone();
        glib::spawn_future_local(async move {
            match crate::waybar::tooltips::Guard::acquire_async("custom-quick_settings").await {
                Ok(guard) if q.open_revision.get() == revision => {
                    *q.tooltip_guard.borrow_mut() = Some(guard);
                }
                Ok(_) => {}
                Err(error) => eprintln!("arch: tooltip suppression: {error}"),
            }
        });
    }

    fn present(
        self: &Rc<Self>,
        monitor: &gdk::Monitor,
        monitors: Vec<gdk::Monitor>,
        anchor: Anchor,
    ) {
        let bottom = anchor.bottom;
        let left = anchor.left;
        self.window.set_monitor(Some(monitor));
        // Only scroll when the controls exceed the available logical height.
        let reserved =
            anchor.distance.unwrap_or(crate::waybar::popup::GAP) + crate::waybar::popup::INSET;
        self.main_scroll
            .set_max_content_height((monitor.geometry().height() - reserved).max(1));
        self.main_scroll.vadjustment().set_value(0.);
        // GDK and layer-shell use logical coordinates at every compositor scale.
        // Clamp the original anchor again if the output's logical width changes.
        let previous = self.monitor_geometry.borrow_mut().take();
        if let Some((monitor, signal)) = previous {
            monitor.disconnect(signal);
        }
        let weak = Rc::downgrade(self);
        let signal = monitor.connect_geometry_notify(move |monitor| {
            if let Some(q) = weak.upgrade() {
                q.main_scroll
                    .set_max_content_height((monitor.geometry().height() - reserved).max(1));
                q.fit_width(monitor.geometry().width(), left);
                q.system.refresh_displays(false);
            }
        });
        self.monitor_geometry
            .replace(Some((monitor.clone(), signal)));
        anchor.apply(&self.window);
        self.fit_width(monitor.geometry().width(), left);
        // Keep GTK widgets between opens; discard only disconnected outputs.
        self.backdrops.borrow_mut().retain(|backdrop| {
            let keep = backdrop.monitor().is_some_and(|m| monitors.contains(&m));
            if !keep {
                backdrop.close();
            }
            keep
        });
        for monitor in monitors {
            if let Some(backdrop) = self
                .backdrops
                .borrow()
                .iter()
                .find(|backdrop| backdrop.monitor().as_ref() == Some(&monitor))
            {
                backdrop.present();
                backdrop_input(backdrop, true);
                continue;
            }
            let backdrop = gtk4::Window::new();
            backdrop.add_css_class("arch-notify-backdrop");
            let clear = gtk4::DrawingArea::new();
            clear.set_draw_func(|_, cr, _, _| {
                cr.set_operator(gtk4::cairo::Operator::Clear);
                let _ = cr.paint();
            });
            backdrop.set_child(Some(&clear));
            backdrop.init_layer_shell();
            backdrop.set_namespace(Some("nox-quick-settings-backdrop"));
            backdrop.set_monitor(Some(&monitor));
            backdrop.set_layer(Layer::Overlay);
            backdrop.set_exclusive_zone(0);
            backdrop.set_keyboard_mode(KeyboardMode::None);
            for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
                backdrop.set_anchor(edge, true);
            }
            let weak = Rc::downgrade(self);
            let click = gtk4::GestureClick::new();
            click.set_button(0);
            click.connect_released(move |_, _, _, _| {
                if let Some(q) = weak.upgrade()
                    && !q.dismiss_device_menu()
                {
                    q.close();
                }
            });
            backdrop.add_controller(click);
            backdrop.present();
            self.backdrops.borrow_mut().push(backdrop);
        }
        // Audio and compositor subscriptions maintain the retained models.
        if self.language_state.borrow().is_none() && !self.language_busy.get() {
            self.refresh_languages();
        }
        self.watch_languages();
        self.motion.popup(&self.window, true, bottom);
    }
    pub fn refresh_languages(self: &Rc<Self>) {
        self.language_revision
            .set(self.language_revision.get().wrapping_add(1));
        if self.language_busy.replace(true) {
            return;
        }
        let q = self.clone();
        glib::spawn_future_local(async move {
            loop {
                let revision = q.language_revision.get();
                let state = gio::spawn_blocking(language_state).await.ok().flatten();
                if revision != q.language_revision.get() {
                    continue;
                }
                if *q.language_state.borrow() == state {
                    break;
                }
                // Retain the buttons across selections so CSS can animate both states.
                if let Some(next) = &state
                    && q.language_state
                        .borrow()
                        .as_ref()
                        .is_some_and(|old| old.codes == next.codes && old.fcitx == next.fcitx)
                {
                    let mut child = q.languages.first_child();
                    for code in &next.codes {
                        let Some(button) = child else { break };
                        if next.current.as_ref() == Some(code) {
                            button.add_css_class("active");
                        } else {
                            button.remove_css_class("active");
                        }
                        child = button.next_sibling();
                    }
                    q.language_state.replace(state);
                    break;
                }
                while let Some(child) = q.languages.first_child() {
                    q.languages.remove(&child);
                }
                if let Some(state) = &state {
                    for code in &state.codes {
                        let (flag, title) = match code.as_str() {
                            "us" => (Some("🇺🇸"), "EN".to_owned()),
                            "mm" => (Some("🇲🇲"), "MY".to_owned()),
                            "" => continue,
                            other => (None, other.to_uppercase()),
                        };
                        let button = gtk4::Button::new();
                        let label = gtk4::Box::new(gtk4::Orientation::Horizontal, 5);
                        label.set_halign(gtk4::Align::Center);
                        label.set_valign(gtk4::Align::Center);
                        if let Some(flag) = flag {
                            label.append(&gtk4::Label::new(Some(flag)));
                        }
                        label.append(&gtk4::Label::new(Some(&title)));
                        button.set_child(Some(&label));
                        button.update_property(&[gtk4::accessible::Property::Label(&title)]);
                        if state.current.as_deref() == Some(code) {
                            button.add_css_class("active");
                        }
                        q.languages.append(&button);
                        let code = code.to_owned();
                        let fcitx = state.fcitx;
                        let weak = Rc::downgrade(&q);
                        button.connect_clicked(move |button| {
                            let code = code.clone();
                            let weak = weak.clone();
                            let button = button.clone();
                            glib::spawn_future_local(async move {
                                let result = gio::spawn_blocking(move || {
                                    switch_language(&code, fcitx).map_err(|e| e.to_string())
                                })
                                .await;
                                if let Ok(Err(error)) = result {
                                    button.set_tooltip_text(Some(&error));
                                }
                                if let Some(q) = weak.upgrade() {
                                    q.refresh_languages();
                                }
                            });
                        });
                    }
                }
                q.language_state.replace(state);
                break;
            }
            q.language_busy.set(false);
        });
    }
    pub fn refresh_fcitx(self: &Rc<Self>) {
        if self
            .language_state
            .borrow()
            .as_ref()
            .is_none_or(|s| s.fcitx)
        {
            self.refresh_languages();
        }
    }
    pub(super) fn feedback_monitor(&self) -> Option<gdk::Monitor> {
        let name = self.focused_output.borrow();
        let monitors = WidgetExt::display(&self.window).monitors();
        monitors
            .iter::<gdk::Monitor>()
            .flatten()
            .find(|m| m.connector().as_deref() == Some(name.as_str()))
            .or_else(|| monitors.item(0).and_downcast())
    }

    pub(super) fn place_feedback(&self, window: &gtk4::Window) {
        let name = self.focused_output.borrow();
        let display = gtk4::prelude::WidgetExt::display(window);
        if display.monitors().n_items() == 1 && window.monitor().is_none() {
            return;
        }
        let monitor = display
            .monitors()
            .iter::<gdk::Monitor>()
            .flatten()
            .find(|m| m.connector().as_deref() == Some(name.as_str()));
        if window.monitor() != monitor {
            window.set_monitor(monitor.as_ref());
        }
    }

    fn watch_languages(self: &Rc<Self>) {
        if self.events.borrow().is_some() || self.events_connecting.get() {
            return;
        }
        let Ok(path) = crate::workflows::runtime::socket(true) else {
            return;
        };
        self.events_connecting.set(true);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let client = gio::SocketClient::new();
            let result = client
                .connect_future(&gio::UnixSocketAddress::new(&path))
                .await;
            let Some(q) = weak.upgrade() else {
                return;
            };
            q.events_connecting.set(false);
            let Ok(connection) = result else {
                return;
            };
            q.events.replace(Some(connection.clone()));
            let stream = gio::DataInputStream::new(&connection.input_stream());
            drop(q);
            if let Ok(Some(name)) = gio::spawn_blocking(|| {
                let outputs = crate::workflows::runtime::request("j/monitors").ok()?;
                let active = outputs.as_array()?.iter().find(|m| m["focused"] == true)?;
                Some(active["name"].as_str()?.to_owned())
            })
            .await
                && let Some(q) = weak.upgrade()
            {
                q.focused_output.replace(name);
            }
            super::motion::refresh_preference().await;
            while let Ok(Some(line)) = stream.read_line_utf8_future(glib::Priority::DEFAULT).await {
                let Some(q) = weak.upgrade() else {
                    return;
                };
                if let Some(event) = line.strip_prefix("focusedmon>>")
                    && let Some((name, _)) = event.split_once(',')
                {
                    q.focused_output.replace(name.to_owned());
                }
                if line.starts_with("activelayout>>") || line.starts_with("configreloaded>>") {
                    q.refresh_languages();
                }
                if line.starts_with("configreloaded>>") {
                    q.system.refresh_blur();
                    q.system.refresh_displays(true);
                    super::motion::refresh_preference().await;
                }
                if line.starts_with("monitorremoved>>") {
                    q.close();
                }
                if matches!(
                    line.strip_prefix("openlayer>>"),
                    Some(
                        "waybar-calendar"
                            | "waybar-battery-menu"
                            | "arch-connectivity"
                            | "logout_dialog"
                            | "spotlight"
                            | "arch-spotlight-menus"
                            | "workspace-layout"
                            | "web-search"
                            | "wallpaper-picker"
                    )
                ) {
                    if q.is_open() {
                        q.close();
                    }
                    if let Some(callback) = q.on_foreign_popup.borrow().as_ref() {
                        callback();
                    }
                }
            }
            if let Some(q) = weak.upgrade() {
                q.events.take();
            }
        });
    }
}
#[derive(Clone, Debug, PartialEq)]
struct LanguageState {
    codes: Vec<String>,
    current: Option<String>,
    fcitx: bool,
}
fn keyboard_language_state(devices: &Value) -> Option<LanguageState> {
    let keyboards = devices["keyboards"].as_array()?;
    // Virtual input methods can be the main keyboard with only one layout.
    let keyboard = keyboards.iter().max_by_key(|k| {
        (
            k["layout"].as_str().unwrap_or("").split(',').count(),
            k["main"] == true,
        )
    })?;
    let codes: Vec<String> = keyboard["layout"]
        .as_str()?
        .split(',')
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    let current = keyboard["active_layout_index"]
        .as_u64()
        .and_then(|i| codes.get(i as usize))
        .cloned();
    Some(LanguageState {
        codes,
        current,
        fcitx: false,
    })
}
const FCITX: &str = "org.fcitx.Fcitx5";
const CONTROLLER: &str = "org.fcitx.Fcitx.Controller1";
fn fcitx_call(
    conn: &gio::DBusConnection,
    method: &str,
    params: Option<&glib::Variant>,
) -> Result<glib::Variant> {
    Ok(conn.call_sync(
        Some(FCITX),
        "/controller",
        CONTROLLER,
        method,
        params,
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        2000,
        gio::Cancellable::NONE,
    )?)
}
fn language_state() -> Option<LanguageState> {
    let hypr = crate::workflows::hypr(&["devices"])
        .ok()
        .and_then(|d| keyboard_language_state(&d));
    if hypr.as_ref().is_some_and(|s| s.codes.len() > 1) {
        return hypr;
    }
    let fcitx = || -> Option<LanguageState> {
        use glib::variant::ToVariant;
        let conn = crate::bus::connect(gio::BusType::Session).ok()?;
        let group = fcitx_call(&conn, "CurrentInputMethodGroup", None)
            .ok()?
            .child_value(0)
            .get::<String>()?;
        let info = fcitx_call(&conn, "InputMethodGroupInfo", Some(&(group,).to_variant())).ok()?;
        let methods = info.child_value(1).get::<Vec<(String, String)>>()?;
        let codes: Vec<_> = methods
            .iter()
            .filter_map(|(id, _)| id.strip_prefix("keyboard-").map(str::to_owned))
            .collect();
        if codes.len() < 2 {
            return None;
        }
        let current = fcitx_call(&conn, "CurrentInputMethod", None)
            .ok()?
            .child_value(0)
            .get::<String>()?
            .strip_prefix("keyboard-")
            .map(str::to_owned);
        Some(LanguageState {
            codes,
            current,
            fcitx: true,
        })
    };
    fcitx().or(hypr)
}
fn switch_language(code: &str, fcitx: bool) -> Result<()> {
    if fcitx {
        use glib::variant::ToVariant;
        let conn = crate::bus::connect(gio::BusType::Session)?;
        fcitx_call(
            &conn,
            "SetCurrentIM",
            Some(&(format!("keyboard-{code}"),).to_variant()),
        )?;
        return Ok(());
    }
    let devices = crate::workflows::hypr(&["devices"])?;
    for keyboard in devices["keyboards"].as_array().into_iter().flatten() {
        if let Some(index) = keyboard["layout"]
            .as_str()
            .unwrap_or("")
            .split(',')
            .position(|s| s.trim() == code)
            && let Some(name) = keyboard["name"].as_str()
        {
            crate::workflows::runtime::hypr_command(&[
                "switchxkblayout",
                name,
                &index.to_string(),
            ])?;
        }
    }
    Ok(())
}

impl Drop for QuickSettings {
    fn drop(&mut self) {
        if let Some((monitor, signal)) = self.monitor_geometry.get_mut().take() {
            monitor.disconnect(signal);
        }
        for backdrop in self.backdrops.get_mut().drain(..) {
            backdrop.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn device_selection_routes_streams_and_tolerates_immovable_streams() {
        for input in [false, true] {
            let mut calls = Vec::new();
            select_device_with(input, "dynamic-device-name", |args| {
                calls.push(args.iter().map(|s| s.to_string()).collect::<Vec<_>>());
                if args.first() == Some(&"--format=json") {
                    Ok(r#"[{"index":17},{"index":29}]"#.into())
                } else if args.get(1) == Some(&"17") {
                    fail("stream cannot be moved")
                } else {
                    Ok(String::new())
                }
            })
            .unwrap();
            assert_eq!(
                calls[0],
                [
                    if input {
                        "set-default-source"
                    } else {
                        "set-default-sink"
                    },
                    "dynamic-device-name"
                ]
            );
            assert_eq!(
                calls[1][2],
                if input {
                    "source-outputs"
                } else {
                    "sink-inputs"
                }
            );
            assert_eq!(
                calls[2],
                [
                    if input {
                        "move-source-output"
                    } else {
                        "move-sink-input"
                    },
                    "17",
                    "dynamic-device-name"
                ]
            );
            assert_eq!(calls[3][1], "29");
        }
        let mut calls = 0;
        assert!(
            select_device_with(false, "missing", |_| {
                calls += 1;
                fail("device disconnected")
            })
            .is_err()
        );
        assert_eq!(calls, 1);
    }
    #[test]
    fn keyboard_layout_indices_are_detected_per_device() {
        let state = keyboard_language_state(&serde_json::json!({"keyboards": [
            {"name":"virtual", "main":true, "layout":"us", "active_layout_index":0},
            {"name":"physical", "main":false, "layout":"mm,us", "active_layout_index":1}
        ]}))
        .unwrap();
        assert_eq!(state.codes, ["mm", "us"]);
        assert_eq!(state.current.as_deref(), Some("us"));
        assert!(!state.fcitx);
        assert!(keyboard_language_state(&serde_json::json!({"keyboards":[]})).is_none());
    }
    #[test]
    fn enumerates_devices_without_fixed_ids_and_excludes_monitor_sources() {
        let value = serde_json::json!([
            {"name":"usb-input", "description":"USB microphone", "properties":{"device.bus":"usb"}, "monitor_of_sink":4294967295u64},
            {"name":"output.monitor", "description":"Monitor"},
            {"name":"headset", "properties":{"device.api":"bluez5"}}
        ]);
        let inputs = devices(&value, true);
        assert_eq!(inputs.len(), 2);
        assert_eq!(inputs[0].description, "USB microphone");
        assert_eq!(inputs[1].icon, crate::icons::glyph("bluetooth"));
        assert_eq!(devices(&value, false).len(), 3);
    }
    #[test]
    #[ignore = "requires a live Hyprland GTK session and Waybar"]
    fn gtk_tooltip_guard_tracks_toggle_escape_and_outside_click() {
        gtk4::init().unwrap();
        let app = gtk4::Application::builder()
            .application_id("org.arch.TooltipGuardTest")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gio::Cancellable::NONE).unwrap();
        let q = QuickSettings::new(&app);
        let display = gtk4::gdk::Display::default().unwrap();
        let monitor = display
            .monitors()
            .item(0)
            .unwrap()
            .downcast::<gtk4::gdk::Monitor>()
            .unwrap();
        let connector = monitor.connector().unwrap();
        let wait_open = || {
            let start = std::time::Instant::now();
            let context = glib::MainContext::default();
            assert!(
                q.window.is_visible(),
                "tooltip round trips cannot gate presentation"
            );
            while q.tooltip_guard.borrow().is_none()
                && start.elapsed() < std::time::Duration::from_secs(3)
            {
                context.iteration(false);
            }
            assert!(q.tooltip_guard.borrow().is_some());
            eprintln!("quick settings open: {:?}", start.elapsed());
        };
        // A completed lease must not reactivate a closed panel.
        q.toggle(&connector, 44, 50);
        q.close();
        let mut cached_backdrops = None;
        for _ in 0..10 {
            q.toggle(&connector, 44, 50);
            wait_open();
            assert!(q.window.is_visible());
            assert!(q.tooltip_guard.borrow().is_some());
            let current = q.backdrops.borrow().clone();
            if let Some(ref cached) = cached_backdrops {
                assert_eq!(&current, cached, "reopening must reuse backdrop widgets");
            } else {
                cached_backdrops = Some(current);
            }
            q.toggle(&connector, 44, 50);
            assert!(!q.is_open());
            assert_eq!(q.window.keyboard_mode(), KeyboardMode::None);
            assert!(q.tooltip_guard.borrow().is_none());
        }
        q.toggle(&connector, 44, 50);
        wait_open();
        let controllers = q.window.observe_controllers();
        for index in 0..controllers.n_items() {
            let item = controllers.item(index).unwrap();
            if let Ok(keys) = item.downcast::<gtk4::EventControllerKey>()
                && keys.name().as_deref() == Some("quick-settings-keys")
            {
                keys.emit_by_name::<bool>(
                    "key-pressed",
                    &[
                        &gtk4::gdk::Key::Escape,
                        &0u32,
                        &gtk4::gdk::ModifierType::empty(),
                    ],
                );
            }
        }
        assert!(!q.is_open());
        assert_eq!(q.window.keyboard_mode(), KeyboardMode::None);
        assert!(q.tooltip_guard.borrow().is_none());
        q.toggle(&connector, 44, 50);
        wait_open();
        let backdrop = q.backdrops.borrow()[0].clone();
        let controllers = backdrop.observe_controllers();
        for index in 0..controllers.n_items() {
            let item = controllers.item(index).unwrap();
            if let Ok(click) = item.downcast::<gtk4::GestureClick>() {
                click.emit_by_name::<()>("released", &[&1i32, &10f64, &10f64]);
            }
        }
        assert!(!q.is_open());
        assert_eq!(q.window.keyboard_mode(), KeyboardMode::None);
        assert!(q.tooltip_guard.borrow().is_none());
        q.window.close();
    }
    #[test]
    #[ignore = "requires a live Hyprland GTK session and audio server"]
    fn gtk_device_selector_reopen_latency() {
        use std::time::{Duration, Instant};
        gtk4::init().unwrap();
        let app = gtk4::Application::builder()
            .application_id("org.arch.DeviceSelectorTest")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gio::Cancellable::NONE).unwrap();
        let q = QuickSettings::new(&app);
        q.content.append(&q.output.button);
        q.content.append(&q.input.button);
        let display = gdk::Display::default().unwrap();
        let provider = gtk4::CssProvider::new();
        provider.load_from_path(crate::common::repo().join(".config/arch/notifications/style.css"));
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_USER,
        );
        let monitor = display
            .monitors()
            .item(0)
            .unwrap()
            .downcast::<gdk::Monitor>()
            .unwrap();
        q.toggle(&monitor.connector().unwrap(), 44, 50);
        let context = glib::MainContext::default();
        let settle = |duration| {
            let until = Instant::now() + duration;
            while Instant::now() < until {
                while context.pending() {
                    context.iteration(false);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        settle(Duration::from_millis(400));
        let scale = &q.system.scale;
        if scale.button.is_mapped() && scale.button.is_sensitive() {
            scale.button.set_active(true);
            settle(Duration::from_millis(250));
            let anchor = scale.button.compute_bounds(&q.window).unwrap();
            let menu = scale.menu.compute_bounds(&q.window).unwrap();
            assert!(scale.menu.is_visible());
            assert_eq!(menu.x().round(), anchor.x().round());
            assert!(menu.x() + menu.width() <= q.window.width() as f32);
            scale.close();
        }

        for selector in [&q.output, &q.input] {
            let row = selector.list.first_child().expect("audio devices loaded");
            let revision = selector.revision.get();
            // Reopening must stay responsive while a backend refresh is in flight.
            selector.busy.set(true);
            let toggle = &selector.button;
            for cycle in 0..24 {
                let start = Instant::now();
                toggle.emit_clicked();
                let call = start.elapsed();
                while !selector.menu.is_mapped() && start.elapsed() < Duration::from_secs(2) {
                    context.iteration(false);
                }
                assert!(
                    selector.menu.is_mapped(),
                    "{} cycle {cycle}: panel={}, menu={}, toggle={}",
                    if selector.input { "input" } else { "output" },
                    q.window.is_visible(),
                    selector.menu.is_visible(),
                    toggle.is_active()
                );
                assert!(selector.button.is_active());
                assert_eq!(
                    selector.revision.get(),
                    revision,
                    "opening must not query audio"
                );
                assert_eq!(selector.list.first_child().as_ref(), Some(&row));
                let painted = Rc::new(Cell::new(false));
                let observed = painted.clone();
                let clock = selector.menu.frame_clock().unwrap();
                let mapped = start.elapsed();
                let menu = selector.menu.clone();
                let signal = clock.connect_after_paint(move |_| {
                    if menu.opacity() > 0. {
                        observed.set(true);
                    }
                });
                selector.menu.queue_draw();
                while !painted.get() && start.elapsed() < Duration::from_secs(2) {
                    context.iteration(false);
                }
                clock.disconnect(signal);
                assert!(painted.get(), "reopened menu must render a frame");
                eprintln!(
                    "{} open {cycle}: call={call:?}, mapped={mapped:?}, painted={:?}",
                    if selector.input { "input" } else { "output" },
                    start.elapsed()
                );
                if cycle % 2 == 0 {
                    toggle.emit_clicked();
                } else {
                    selector.close();
                }
                assert!(!selector.menu.opened());
                assert!(
                    !selector.button.is_active(),
                    "dismissal must reset the toggle"
                );
                // Exercise both mid-exit reversals and fully dismissed menus.
                settle(Duration::from_millis(if cycle >= 11 {
                    180
                } else if cycle % 2 == 0 {
                    0
                } else {
                    30
                }));
            }
            selector.busy.set(false);
            selector.refresh();
            settle(Duration::from_millis(200));
            assert_eq!(
                selector.list.first_child().as_ref(),
                Some(&row),
                "unchanged snapshot retains rows"
            );
        }
        for _ in 0..8 {
            q.output.button.set_active(true);
            assert!(q.output.menu.is_visible());
            assert_eq!(
                q.output.menu.native(),
                q.window.native(),
                "reopening must stay on the panel's existing Wayland surface"
            );
            q.input.button.set_active(true);
            assert!(!q.output.menu.opened());
            assert!(q.input.menu.is_visible());
            q.close();
            assert!(!q.output.menu.opened() && !q.input.menu.opened());
            let start = Instant::now();
            q.toggle(&monitor.connector().unwrap(), 44, 50);
            while !q.window.is_visible() && start.elapsed() < Duration::from_secs(2) {
                context.iteration(false);
            }
            assert!(q.window.is_visible());
        }
        q.close();
        q.window.close();
    }
}
