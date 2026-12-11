//! Compact Quick Settings surfaces and shared anchored device selectors.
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
    pub button: gtk4::MenuButton,
    popover: gtk4::Popover,
    list: gtk4::ListBox,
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
        let button = gtk4::MenuButton::new();
        // Keep the existing button surface and CSS on MenuButton's button node.
        // MenuButton itself owns popup layout, focus and grab synchronization.
        button
            .first_child()
            .expect("MenuButton has a button node")
            .add_css_class("device-selector");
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
        let popover = gtk4::Popover::new();
        popover.add_css_class("quick-device-menu");
        popover.set_has_arrow(false);
        popover.set_autohide(true);
        popover.set_position(gtk4::PositionType::Bottom);
        popover.set_offset(0, 4);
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
        popover.set_child(Some(&scroll));
        button.set_popover(Some(&popover));
        Rc::new(Self {
            button,
            popover,
            list,
            scroll,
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
    fn prepare(&self) {
        // GTK width() excludes CSS padding and borders; allocation includes them.
        #[allow(deprecated)]
        let width = self.button.allocated_width();
        self.scroll.set_width_request((width - 10).max(1));
        self.popover.set_width_request(width);
        let above = self
            .button
            .root()
            .and_downcast::<gtk4::Window>()
            .is_some_and(|window| {
                let Some(bounds) = self.button.compute_bounds(&window) else {
                    return false;
                };
                let Some(monitor) = window.monitor() else {
                    return false;
                };
                let menu_height = self
                    .list
                    .measure(gtk4::Orientation::Vertical, width - 10)
                    .1
                    .min(224)
                    + 10;
                window.margin(Edge::Top)
                    + bounds.y() as i32
                    + bounds.height() as i32
                    + 4
                    + menu_height
                    > monitor.geometry().height()
            });
        self.button.set_direction(if above {
            gtk4::ArrowType::Up
        } else {
            gtk4::ArrowType::Down
        });
        self.popover.set_offset(0, if above { -4 } else { 4 });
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
                if let Ok(Ok(state)) = &result
                    && s.state.borrow().as_ref() == Some(state)
                {
                    if revision != s.revision.get() {
                        continue;
                    }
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
                                    s.popover.popdown();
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
                    }
                    _ => {
                        // Preserve the last usable snapshot during a backend reconnect.
                        if s.state.borrow().is_none() {
                            s.label.set_text("Audio unavailable");
                            s.button.set_sensitive(false);
                        }
                    }
                }
                if revision == s.revision.get() {
                    break;
                }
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
    opening: Cell<bool>,
    open_revision: Cell<u64>,
    events: RefCell<Option<gio::SocketConnection>>,
    events_connecting: Cell<bool>,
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
        let header = gtk4::Label::new(Some("Quick Settings"));
        header.set_xalign(0.0);
        header.add_css_class("quick-header");
        root.append(&header);
        root.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
        let language_padding = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        language_padding.add_css_class("quick-content");
        let languages = gtk4::Box::new(gtk4::Orientation::Horizontal, 2);
        languages.set_homogeneous(true);
        languages.add_css_class("quick-languages");
        language_padding.append(&languages);
        root.append(&language_padding);
        root.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        content.add_css_class("quick-content");
        root.append(&content);
        window.set_child(Some(&root));
        let output = DeviceSelector::new(false);
        let input = DeviceSelector::new(true);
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
            opening: Cell::new(false),
            open_revision: Cell::new(0),
            events: RefCell::default(),
            events_connecting: Cell::new(false),
        });
        for (selector, other) in [(&q.output, &q.input), (&q.input, &q.output)] {
            let weak = Rc::downgrade(selector);
            let other = Rc::downgrade(other);
            // GTK invokes this for each opening, before mapping the popup. It
            // also resets the toggle on Escape, outside click and row selection.
            selector.button.set_create_popup_func(move |_| {
                if let Some(other) = other.upgrade() {
                    other.popover.popdown();
                }
                if let Some(s) = weak.upgrade() {
                    // Panel opening and audio events already refresh devices.
                    // Reopening the cached menu needs no new pactl processes.
                    s.prepare();
                }
            });
        }
        let weak = Rc::downgrade(&q);
        let keys = gtk4::EventControllerKey::new();
        keys.set_name(Some("quick-settings-keys"));
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                if let Some(q) = weak.upgrade() {
                    if q.output.popover.is_visible() {
                        q.output.popover.popdown();
                    } else if q.input.popover.is_visible() {
                        q.input.popover.popdown();
                    } else {
                        q.close();
                    }
                }
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        q.window.add_controller(keys);
        q.watch_languages();
        q.output.refresh();
        q.input.refresh();
        q
    }
    pub fn close(&self) {
        self.opening.set(false);
        self.open_revision
            .set(self.open_revision.get().wrapping_add(1));
        self.output.popover.popdown();
        self.input.popover.popdown();
        self.window.set_visible(false);
        for backdrop in self.backdrops.borrow().iter() {
            backdrop.set_visible(false);
        }
    }
    pub fn toggle(self: &Rc<Self>, name: &str, top: i32, left: i32) {
        if self.window.is_visible() || self.opening.get() {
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
        self.opening.set(true);
        let revision = self.open_revision.get().wrapping_add(1);
        self.open_revision.set(revision);
        let q = self.clone();
        let monitor = monitor.clone();
        glib::spawn_future_local(async move {
            let guard =
                crate::waybar::tooltips::Guard::acquire_async("custom-quick_settings").await;
            if q.open_revision.get() != revision {
                return;
            }
            q.opening.set(false);
            match guard {
                Ok(guard) => *q.tooltip_guard.borrow_mut() = Some(guard),
                Err(error) => {
                    eprintln!("arch: tooltip suppression: {error}");
                    return;
                }
            }
            q.present(&monitor, monitors, top, left);
        });
    }
    fn present(
        self: &Rc<Self>,
        monitor: &gdk::Monitor,
        monitors: Vec<gdk::Monitor>,
        top: i32,
        left: i32,
    ) {
        self.window.set_monitor(Some(monitor));
        self.window.set_margin(Edge::Top, top);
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
            backdrop.set_exclusive_zone(-1);
            backdrop.set_keyboard_mode(KeyboardMode::None);
            for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
                backdrop.set_anchor(edge, true);
            }
            let weak = Rc::downgrade(self);
            let click = gtk4::GestureClick::new();
            click.set_button(0);
            click.connect_released(move |_, _, _, _| {
                if let Some(q) = weak.upgrade() {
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
        self.window.present();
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
            while let Ok(Some(line)) = stream.read_line_utf8_future(glib::Priority::DEFAULT).await {
                let Some(q) = weak.upgrade() else {
                    return;
                };
                if line.starts_with("activelayout>>") || line.starts_with("configreloaded>>") {
                    q.refresh_languages();
                }
                if line.starts_with("monitorremoved>>") {
                    q.close();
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
            while !q.window.is_visible() && start.elapsed() < std::time::Duration::from_secs(3) {
                context.iteration(false);
            }
            assert!(q.window.is_visible());
            eprintln!("quick settings open: {:?}", start.elapsed());
        };
        // Closing during asynchronous tooltip acquisition must cancel presentation.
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
            assert!(!q.window.is_visible());
            assert!(q.tooltip_guard.borrow().is_none());
            assert!(q.backdrops.borrow().iter().all(|w| !w.is_visible()));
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
        assert!(!q.window.is_visible());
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
        assert!(!q.window.is_visible());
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
            let toggle = selector
                .button
                .first_child()
                .unwrap()
                .downcast::<gtk4::ToggleButton>()
                .unwrap();
            for cycle in 0..12 {
                let start = Instant::now();
                toggle.emit_clicked();
                let call = start.elapsed();
                while !selector.popover.is_mapped() && start.elapsed() < Duration::from_secs(2) {
                    context.iteration(false);
                }
                assert!(
                    selector.popover.is_mapped(),
                    "{} cycle {cycle}: panel={}, menu={}, toggle={}",
                    if selector.input { "input" } else { "output" },
                    q.window.is_visible(),
                    selector.popover.is_visible(),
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
                let clock = selector.popover.frame_clock().unwrap();
                let signal = clock.connect_after_paint(move |_| observed.set(true));
                selector.popover.queue_draw();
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
                    selector.popover.popdown();
                }
                assert!(!selector.popover.is_visible());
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
            q.output.button.popup();
            assert!(q.output.popover.is_visible());
            q.input.button.popup();
            assert!(!q.output.popover.is_visible());
            assert!(q.input.popover.is_visible());
            q.close();
            assert!(!q.output.popover.is_visible() && !q.input.popover.is_visible());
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
