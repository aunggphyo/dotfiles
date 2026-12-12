//! Compact Quick Settings surfaces and shared anchored device selectors.
use super::motion::{MotionBin, TOKENS, backdrop_input};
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
    state: RefCell<Option<(String, Vec<Device>)>>,
}
impl DeviceSelector {
    fn new(input: bool) -> Rc<Self> {
        let button = gtk4::ToggleButton::new();
        button.add_css_class("device-selector");
        button.update_property(&[gtk4::accessible::Property::Label(if input {
            "Microphone device"
        } else {
            "Output device"
        })]);
        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let icon = gtk4::Label::new(Some(if input {
            crate::icons::glyph("mic")
        } else {
            crate::icons::glyph("speaker")
        }));
        let label = gtk4::Label::new(Some("Unavailable"));
        label.set_hexpand(true);
        label.set_max_width_chars(1);
        label.set_xalign(0.0);
        label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        row.append(&icon);
        row.append(&label);
        row.append(&gtk4::Label::new(Some(crate::icons::glyph("chevron-down"))));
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
        Rc::new(Self {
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
            state: RefCell::default(),
        })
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
            below >= padding + height || below >= above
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
                                let weak = Rc::downgrade(&s);
                                let device = device.clone();
                                row.connect_activate(move |_| {
                                    let Some(s) = weak.upgrade() else {
                                        return;
                                    };
                                    s.close();
                                    s.select(device.name.clone());
                                });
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
    pub output: Rc<DeviceSelector>,
    pub input: Rc<DeviceSelector>,
    languages: gtk4::Box,
    language_busy: Cell<bool>,
    language_revision: Cell<u64>,
    language_state: RefCell<Option<LanguageState>>,
    backdrops: RefCell<Vec<gtk4::Window>>,
    motion: MotionBin,
    open_revision: Cell<u64>,
    events: RefCell<Option<gio::SocketConnection>>,
    events_connecting: Cell<bool>,
    pub on_foreign_popup: RefCell<Option<Rc<dyn Fn()>>>,
}
fn quick_symbol(name: &str, size: i32) -> gtk4::Image {
    let image = gtk4::Image::new();
    image.set_pixel_size(size);
    image.set_valign(gtk4::Align::Center);
    if let Some(css) = super::model::css_path() {
        let path = css
            .with_file_name("icons")
            .join(format!("lucide-{name}-symbolic.svg"));
        let file = gio::File::for_path(path);
        image.set_paintable(Some(&gtk4::IconPaintable::for_file(
            &file,
            size,
            image.scale_factor(),
        )));
    }
    image
}

impl QuickSettings {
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
        // Margins are relative to the physical output, including Waybar's zone.
        window.set_exclusive_zone(-1);
        window.set_keyboard_mode(KeyboardMode::Exclusive);
        window.set_anchor(Edge::Top, true);
        window.set_anchor(Edge::Left, true);
        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        root.set_width_request(350);
        root.add_css_class("quick-settings");
        let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        header.add_css_class("quick-header");
        let title = gtk4::Label::new(Some("Quick Settings"));
        title.set_hexpand(true);
        title.set_xalign(0.0);
        let monitor = gtk4::Button::new();
        monitor.set_child(Some(&quick_symbol("activity", 13)));
        monitor.set_widget_name("quick-system-monitor");
        monitor.add_css_class("quick-system-monitor");
        monitor.set_tooltip_text(Some("System Monitor"));
        monitor.update_property(&[gtk4::accessible::Property::Label("System Monitor")]);
        let cleanup = gtk4::Button::with_label(crate::icons::glyph("trash"));
        cleanup.set_widget_name("quick-cleanup-manager");
        cleanup.add_css_class("quick-system-monitor");
        cleanup.set_tooltip_text(Some("Cleanup Manager"));
        cleanup.update_property(&[gtk4::accessible::Property::Label("Cleanup Manager")]);
        let update = gtk4::Button::with_label(crate::icons::glyph("download"));
        update.set_widget_name("quick-update-dotfiles");
        update.add_css_class("quick-system-monitor");
        update.set_tooltip_text(Some("Update Dotfiles"));
        update.update_property(&[gtk4::accessible::Property::Label("Update Dotfiles")]);
        header.append(&title);
        header.append(&update);
        header.append(&cleanup);
        header.append(&monitor);
        root.append(&header);
        root.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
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
        root.append(&language_row);
        root.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        content.add_css_class("quick-content");
        root.append(&content);
        let overlay = gtk4::Overlay::new();
        overlay.set_child(Some(&root));
        let motion = MotionBin::new(&overlay);
        window.set_child(Some(&motion));
        let output = DeviceSelector::new(false);
        let input = DeviceSelector::new(true);
        for selector in [&output, &input] {
            overlay.add_overlay(&selector.menu);
            overlay.set_measure_overlay(&selector.menu, false);
            overlay.set_clip_overlay(&selector.menu, true);
        }
        let q = Rc::new(Self {
            tooltip_guard,
            window,
            content,
            output,
            input,
            languages,
            language_busy: Cell::new(false),
            language_revision: Cell::new(0),
            language_state: RefCell::default(),
            backdrops: RefCell::default(),
            motion,
            open_revision: Cell::new(0),
            events: RefCell::default(),
            events_connecting: Cell::new(false),
            on_foreign_popup: RefCell::default(),
        });
        // Keep the dropdown inside the existing GTK surface. Opening it
        // needs neither a Wayland popup/grab nor a new audio query.
        for (selector, other) in [(&q.output, &q.input), (&q.input, &q.output)] {
            let weak = Rc::downgrade(selector);
            let other = Rc::downgrade(other);
            selector.button.connect_toggled(move |button| {
                let Some(s) = weak.upgrade() else { return };
                if !button.is_active() {
                    s.menu.dropdown(false, s.open_above.get());
                    return;
                }
                if let Some(other) = other.upgrade() {
                    other.close();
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
            for s in [&q.output, &q.input] {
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
                    let _ = crate::update::launch();
                });
            }
        });
        let weak = Rc::downgrade(&q);
        monitor.connect_clicked(move |button| {
            let Some(q) = weak.upgrade() else { return };
            let revision = q.open_revision.get();
            let weak = weak.clone();
            let button = button.clone();
            glib::spawn_future_local(async move {
                let result = gio::spawn_blocking(|| {
                    let launch = || -> Result<()> {
                        let arch = std::env::current_exe()?;
                        crate::workflows::launch_current_terminal(&arch, &["top"])
                    };
                    launch().map_err(|e| e.to_string())
                })
                .await;
                match result {
                    Ok(Ok(())) => {
                        if let Some(q) = weak.upgrade()
                            && q.open_revision.get() == revision
                        {
                            q.close();
                        }
                    }
                    Ok(Err(error)) => button.set_tooltip_text(Some(&error)),
                    Err(_) => button.set_tooltip_text(Some("Could not launch System Monitor")),
                }
            });
        });
        let weak = Rc::downgrade(&q);
        cleanup.connect_clicked(move |button| {
            let Some(q) = weak.upgrade() else { return };
            let start = || -> Result<()> {
                let arch = crate::common::home()?.join(crate::desktop::INSTALL_PATH);
                crate::workflows::runtime::spawn(
                    arch.to_str().ok_or("Invalid Arch executable path")?,
                    &["clean"],
                )?;
                Ok(())
            };
            match start() {
                Ok(()) => {
                    q.close();
                    q.window.set_visible(false);
                }
                Err(error) => button.set_tooltip_text(Some(&error.to_string())),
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
                for backdrop in q.backdrops.borrow().iter() {
                    backdrop.set_visible(false);
                }
            }
        });
        q.watch_languages();
        q.output.refresh();
        q.input.refresh();
        q
    }
    fn dismiss_device_menu(&self) -> bool {
        for selector in [&self.output, &self.input] {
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
        self.output.close();
        self.input.close();
        self.tooltip_guard.borrow_mut().take();
        self.motion
            .popup(&self.window, false, self.window.is_anchor(Edge::Bottom));
        for backdrop in self.backdrops.borrow().iter() {
            backdrop.set_visible(false);
        }
    }

    #[cfg(test)]
    pub fn toggle(self: &Rc<Self>, name: &str, top: i32, left: i32) {
        self.toggle_at(name, top, left, false);
    }

    pub fn toggle_at(self: &Rc<Self>, name: &str, distance: i32, left: i32, bottom: bool) {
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
        self.present(&monitor, monitors, distance, left, bottom);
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
        distance: i32,
        left: i32,
        bottom: bool,
    ) {
        self.window.set_monitor(Some(monitor));
        self.window.set_anchor(Edge::Top, !bottom);
        self.window.set_anchor(Edge::Bottom, bottom);
        self.window.set_margin(
            if bottom { Edge::Bottom } else { Edge::Top },
            distance - TOKENS.popup_enter_offset,
        );
        self.window.set_margin(Edge::Left, left);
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
            super::motion::refresh_preference().await;
            while let Ok(Some(line)) = stream.read_line_utf8_future(glib::Priority::DEFAULT).await {
                let Some(q) = weak.upgrade() else {
                    return;
                };
                if line.starts_with("activelayout>>") || line.starts_with("configreloaded>>") {
                    q.refresh_languages();
                }
                if line.starts_with("configreloaded>>") {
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
                            | "ssh-manager"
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
        for selector in [&q.output, &q.input] {
            let row = selector.list.first_child().expect("audio devices loaded");
            let revision = selector.revision.get();
            // Reopening must stay responsive while a backend refresh is in flight.
            selector.busy.set(true);
            let toggle = &selector.button;
            for cycle in 0..12 {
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
                let signal = clock.connect_after_paint(move |_| observed.set(true));
                selector.menu.queue_draw();
                while !painted.get() && start.elapsed() < Duration::from_secs(2) {
                    context.iteration(false);
                }
                clock.disconnect(signal);
                assert!(painted.get(), "reopened menu must render a frame");
                eprintln!(
                    "{} open {cycle}: call={call:?}, painted={:?}",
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
                settle(Duration::from_millis(if cycle % 2 == 0 { 0 } else { 30 }));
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
