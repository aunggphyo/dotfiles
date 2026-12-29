//! Retained Quick Settings controls. All device I/O runs on GIO workers.
use super::{DeviceSelector, hardware_section, quick_symbol};
use crate::{
    common::Result,
    devices::brightness::keyboard::Keyboard,
    notify::{motion::TOKENS, segmented::SegmentedControl},
    workflows::{
        appearance::{self, Appearance},
        blur::{self, Blur},
        displays::{self, MonitorChange},
        night_light::{self, NightLight},
        runtime::{array, hypr},
    },
};
use gtk4::{gio, glib, prelude::*};
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    os::fd::OwnedFd,
    path::{Path, PathBuf},
    rc::Rc,
};

fn row(icon: &str, title: &str, control: &impl IsA<gtk4::Widget>) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.add_css_class("quick-system-row");
    row.append(&quick_symbol(icon, 18));
    let label = gtk4::Label::new(Some(title));
    label.set_hexpand(true);
    label.set_xalign(0.0);
    row.append(&label);
    control.set_valign(gtk4::Align::Center);
    row.append(control);
    row.set_visible(false);
    row
}

pub(super) fn switch(title: &str) -> gtk4::Switch {
    let switch = gtk4::Switch::new();
    switch.add_css_class("arch-soft-switch");
    // The soft switch CSS hides these status icons. GTK still resolves
    // their names while measuring, so clear them before the first map.
    let mut child = switch.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        if let Ok(image) = widget.downcast::<gtk4::Image>() {
            image.clear();
        }
    }
    switch.update_property(&[gtk4::accessible::Property::Label(title)]);
    switch
}

fn slider(
    title: &str,
    lower: f64,
    upper: f64,
    step: f64,
) -> (gtk4::Box, SegmentedControl, gtk4::Label) {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.add_css_class("quick-system-slider");
    let control = SegmentedControl::stepped(lower, upper, step);
    control.widget.set_content_height(22);
    control
        .widget
        .update_property(&[gtk4::accessible::Property::Label(title)]);
    let value = gtk4::Label::new(None);
    value.add_css_class("percentage");
    value.set_width_chars(6);
    value.set_xalign(1.0);
    row.append(&control.widget);
    row.append(&value);
    (row, control, value)
}

const LOGIN: &str = "org.freedesktop.login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const LOGIN_PATH: &str = "/org/freedesktop/login1";

fn inhibit_idle() -> Result<OwnedFd> {
    use glib::variant::{Handle, ToVariant};
    let connection = crate::bus::connect(gio::BusType::System)?;
    // Hypridle consumes logind's idle inhibition, which leaves explicit sleep and lock available.
    let (reply, fds) = connection.call_with_unix_fd_list_sync(
        Some(LOGIN),
        LOGIN_PATH,
        MANAGER,
        "Inhibit",
        Some(&("idle", "Arch Quick Settings", "Keep Awake is on", "block").to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        2000,
        gio::UnixFDList::NONE,
        gio::Cancellable::NONE,
    )?;
    let (Handle(index),) = reply
        .get()
        .ok_or("logind did not return an inhibitor handle")?;
    Ok(fds
        .ok_or("logind did not return an inhibitor descriptor")?
        .get(index)?)
}

#[derive(Clone)]
enum Work {
    Displays { probe_night_light: bool },
    KeyboardProbe,
    ReadNight,
    ReadKeyboard(PathBuf),
    Night(NightLight),
    Awake,
    Scale(String, f64),
    RefreshRate(String, String),
    Keyboard(Keyboard, u32),
    ReadBlur,
    BlurEnabled(bool),
    BlurSize(u8),
    Opacity(u8),
    Appearance(Appearance),
    SystemAppearance(String),
}

#[derive(Default)]
struct Update {
    monitors: Option<Vec<Value>>,
    night_supported: Option<bool>,
    blur: Option<Blur>,
    opacity: Option<u8>,
    night: Option<NightLight>,
    keyboard: Option<Option<Keyboard>>,
    inhibitor: Option<OwnedFd>,
    appearance: Option<(Appearance, String)>,
    error: Option<String>,
}

impl Work {
    fn execute(self) -> Update {
        let changing_blur = matches!(self, Self::BlurEnabled(_) | Self::BlurSize(_));
        let mut update = Update::default();
        let mut get_displays = |probe: bool| {
            let monitors = hypr(&["monitors"])?;
            if probe {
                update.night_supported = Some(night_light::supported(array(&monitors)));
                update.night = night_light::read().ok();
            }
            update.monitors = Some(array(&monitors).to_vec());
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let result = match self {
            Self::Displays { probe_night_light } => get_displays(probe_night_light),
            Self::KeyboardProbe => {
                update.keyboard = Some(Keyboard::discover().ok());
                Ok(())
            }
            Self::ReadNight => {
                update.night = night_light::read().ok();
                Ok(())
            }
            Self::ReadKeyboard(path) => {
                update.keyboard = Some(Keyboard::read(path).ok());
                Ok(())
            }
            Self::Night(state) => match night_light::set(state) {
                Ok(state) => {
                    update.night = Some(state);
                    Ok(())
                }
                Err(error) => {
                    update.night = night_light::read().ok();
                    Err(error)
                }
            },
            Self::Awake => inhibit_idle().map(|fd| update.inhibitor = Some(fd)),
            Self::Scale(port, scale) => {
                let result = displays::set_monitor(&port, MonitorChange::Scale(scale));
                let read = get_displays(false);
                result.and(read)
            }
            Self::RefreshRate(port, mode) => {
                let result = displays::set_monitor(&port, MonitorChange::Mode(&mode));
                let read = get_displays(false);
                result.and(read)
            }
            Self::Keyboard(device, value) => match device.set(value) {
                Ok(device) => {
                    update.keyboard = Some(Some(device));
                    Ok(())
                }
                Err(error) => {
                    update.keyboard = Some(Keyboard::read(device.path).ok());
                    Err(error)
                }
            },
            Self::ReadBlur => {
                update.opacity = Some(blur::opacity());
                Blur::current().map(|b| update.blur = Some(b))
            }
            Self::BlurEnabled(enabled) => {
                Blur::change(|b| b.enabled = enabled).map(|b| update.blur = Some(b))
            }
            Self::BlurSize(size) => Blur::change(|b| b.size = size).map(|b| update.blur = Some(b)),
            Self::Opacity(percent) => {
                let result = blur::set_opacity(percent);
                update.opacity = Some(blur::opacity());
                result
            }
            Self::Appearance(mode) => {
                let result = appearance::set(mode);
                update.appearance = appearance::current();
                result
            }
            Self::SystemAppearance(_) => {
                let result = appearance::follow_system();
                update.appearance = appearance::current();
                result
            }
        };
        if result.is_err() && changing_blur {
            update.blur = Blur::current().ok();
        }
        update.error = result.err().map(|error| error.to_string());
        update
    }
}

pub(super) struct SystemControls {
    pub(super) sounds: std::cell::OnceCell<std::rc::Weak<crate::notify::sound::Sounds>>,
    pub(super) appearance_sliders: gtk4::Box,
    pub(super) display: gtk4::Box,
    pub(super) appearance_controls: gtk4::Box,
    night_row: gtk4::Box,
    night_switch: gtk4::Switch,
    temperature: SegmentedControl,
    temperature_label: gtk4::Label,
    temperature_section: gtk4::Revealer,
    awake: gtk4::Switch,
    scale_row: gtk4::Box,
    pub scale: Rc<DeviceSelector>,
    rate_row: gtk4::Box,
    pub rate: Rc<DeviceSelector>,
    keyboard_section: gtk4::Revealer,
    keyboard_button: gtk4::Button,
    keyboard_level: SegmentedControl,
    keyboard_label: gtk4::Label,
    keyboard_previous: Cell<u32>,
    keyboard_watch: RefCell<Option<gio::FileMonitor>>,
    appearance_buttons: Vec<(Appearance, gtk4::Button)>,
    appearance_row: gtk4::Box,
    blur: gtk4::Switch,
    strength: SegmentedControl,
    strength_label: gtk4::Label,
    opacity: SegmentedControl,
    opacity_label: gtk4::Label,
    background_css: gtk4::CssProvider,
    rendered_blur: Cell<Option<Blur>>,
    port: RefCell<String>,
    monitors: RefCell<Vec<Value>>,
    night: Cell<Option<NightLight>>,
    night_supported: Cell<bool>,
    keyboard: RefCell<Option<Keyboard>>,
    inhibitor: RefCell<Option<OwnedFd>>,
    settings: Option<gio::Settings>,
    appearance: RefCell<Option<(Appearance, String)>>,
    queue: RefCell<VecDeque<Work>>,
    running: Cell<bool>,
    syncing: Cell<bool>,
    watchers: RefCell<Vec<gio::FileMonitor>>,
}

impl SystemControls {
    pub fn new() -> Rc<Self> {
        let display = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        let appearance_controls = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        let night_switch = switch("Night Light");
        let night_row = row("moon-star", "Night Light", &night_switch);
        display.append(&night_row);
        let (temperature_row, temperature, temperature_label) =
            slider("Color temperature", 2500.0, 6500.0, 100.0);
        temperature_row.prepend(&quick_symbol("thermometer", 18));
        let temperature_section = gtk4::Revealer::builder()
            .transition_type(gtk4::RevealerTransitionType::SlideDown)
            .transition_duration(TOKENS.content)
            .child(&temperature_row)
            .build();
        display.append(&temperature_section);
        let awake = switch("Keep Awake");
        let awake_row = row("coffee", "Keep Awake", &awake);
        awake_row.set_visible(true);
        display.append(&awake_row);
        let scale = DeviceSelector::compact("Display Scale");
        let scale_row = row("scaling", "Display Scale", &scale.button);
        display.append(&scale_row);
        let segments = gtk4::Box::new(gtk4::Orientation::Horizontal, 2);
        segments.set_homogeneous(true);
        segments.add_css_class("quick-appearance");
        let appearance_buttons = [
            (Appearance::Light, "Light", "sun"),
            (Appearance::Dark, "Dark", "moon"),
            (Appearance::Auto, "Auto", "monitor"),
        ]
        .into_iter()
        .map(|(mode, label, icon)| {
            let button = gtk4::Button::new();
            button.set_child(Some(&quick_symbol(icon, 16)));
            button.set_tooltip_text(Some(label));
            button.update_property(&[gtk4::accessible::Property::Label(label)]);
            segments.append(&button);
            (mode, button)
        })
        .collect();
        let appearance_row = row("palette", "Appearance", &segments);
        appearance_controls.append(&appearance_row);
        let blur = switch("System Blur");
        blur.set_sensitive(false);
        let blur_row = row("droplets", "System Blur", &blur);
        blur_row.set_visible(true);
        appearance_controls.append(&blur_row);
        let sliders = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        let strength = SegmentedControl::stepped(0., 40., 1.);
        let opacity = SegmentedControl::stepped(20., 100., 1.);
        strength.widget.set_sensitive(false);
        opacity.set_value(blur::opacity().into());
        let (strength_row, strength_label) =
            hardware_section("Blur Strength", &quick_symbol("settings-2", 18), &strength);
        let (opacity_row, opacity_label) =
            hardware_section("Window Opacity", &quick_symbol("eye", 18), &opacity);
        strength_row.add_css_class("quick-content");
        opacity_row.add_css_class("quick-content");
        sliders.append(&strength_row);
        sliders.append(&opacity_row);
        let background_css = gtk4::CssProvider::new();
        gtk4::style_context_add_provider_for_display(
            &display.display(),
            &background_css,
            gtk4::STYLE_PROVIDER_PRIORITY_USER + 1,
        );
        let keyboard_level = SegmentedControl::stepped(0.0, 1.0, 1.0);
        let keyboard_button = gtk4::Button::new();
        keyboard_button.set_child(Some(&quick_symbol("keyboard", 18)));
        keyboard_button.set_tooltip_text(Some("Toggle keyboard backlight"));
        keyboard_button.update_property(&[gtk4::accessible::Property::Label(
            "Toggle keyboard backlight",
        )]);
        let (keyboard_row, keyboard_label) =
            hardware_section("Keyboard Backlight", &keyboard_button, &keyboard_level);
        let keyboard_section = gtk4::Revealer::builder()
            .transition_type(gtk4::RevealerTransitionType::SlideDown)
            .transition_duration(TOKENS.content)
            .child(&keyboard_row)
            .build();
        let rate = DeviceSelector::compact("Refresh Rate");
        let rate_row = row("monitor", "Refresh Rate", &rate.button);
        display.append(&rate_row);

        let controls = Rc::new(Self {
            appearance_sliders: sliders,
            display,
            appearance_controls,
            night_row,
            night_switch,
            temperature,
            temperature_label,
            temperature_section,
            awake,
            scale_row,
            scale,
            rate_row,
            rate,
            sounds: Default::default(),
            keyboard_section,
            keyboard_button,
            keyboard_level,
            keyboard_label,
            keyboard_previous: Cell::default(),
            keyboard_watch: RefCell::default(),
            appearance_buttons,
            appearance_row,
            blur,
            strength,
            strength_label,
            opacity,
            opacity_label,
            background_css,
            rendered_blur: Cell::default(),
            port: RefCell::default(),
            monitors: RefCell::default(),
            night: Cell::default(),
            night_supported: Cell::default(),
            keyboard: RefCell::default(),
            inhibitor: RefCell::default(),
            settings: appearance::settings(),
            appearance: RefCell::default(),
            queue: RefCell::default(),
            running: Cell::default(),
            syncing: Cell::default(),
            watchers: RefCell::default(),
        });
        controls.render_values();
        controls.refresh_blur();
        controls.connect();
        controls.submit(Work::Displays {
            probe_night_light: true,
        });
        controls.submit(Work::KeyboardProbe);
        let weak = Rc::downgrade(&controls);
        glib::spawn_future_local(async move {
            let state = gio::spawn_blocking(|| {
                appearance::available()
                    .then(|| {
                        if let Err(error) = appearance::restore() {
                            eprintln!("Quick Settings appearance: {error}");
                        }
                        appearance::current()
                    })
                    .flatten()
            })
            .await;
            if let (Some(controls), Ok(Some(state))) = (weak.upgrade(), state) {
                controls.render_appearance(state.0);
                controls.appearance.replace(Some(state));
                controls.appearance_row.set_visible(true);
            }
        });
        controls
    }

    pub fn append_keyboard_backlight(&self, parent: &gtk4::Box, spacing: i32) {
        // Include the gap in the reveal so an unsupported keyboard adds zero height.
        if let Some(row) = self.keyboard_section.child() {
            row.set_margin_top(spacing);
        }
        parent.append(&self.keyboard_section);
    }

    fn render_values(&self) {
        self.strength.widget.set_sensitive(self.blur.is_active());
        self.strength_label
            .set_text(&format!("{} px", self.strength.value() as u8));
        self.opacity_label
            .set_text(&format!("{}%", self.opacity.value() as u8));
    }

    pub fn refresh_blur(self: &Rc<Self>) {
        self.submit(Work::ReadBlur);
    }

    fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.blur.connect_active_notify(move |button| {
            if let Some(s) = weak.upgrade().filter(|s| !s.syncing.get()) {
                s.render_values();
                s.submit(Work::BlurEnabled(button.is_active()));
            }
        });
        for (slider, work) in [
            (&self.strength, Work::BlurSize as fn(u8) -> Work),
            (&self.opacity, Work::Opacity),
        ] {
            let weak = Rc::downgrade(self);
            slider.connect_value_changed(move |slider| {
                if let Some(s) = weak.upgrade().filter(|s| !s.syncing.get()) {
                    s.render_values();
                    s.submit(work(slider.value() as u8));
                }
            });
        }
        // Hyprland's external eval commands do not emit configreloaded.
        let weak = Rc::downgrade(self);
        glib::timeout_add_seconds_local(1, move || {
            let Some(s) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if s.display.is_mapped() && !s.running.get() {
                s.refresh_blur();
            }
            glib::ControlFlow::Continue
        });
        let weak = Rc::downgrade(self);
        self.night_switch.connect_active_notify(move |switch| {
            let Some(s) = weak.upgrade().filter(|s| !s.syncing.get()) else {
                return;
            };
            let enabled = switch.is_active();
            s.temperature_section.set_reveal_child(enabled);
            s.submit(Work::Night(NightLight {
                enabled,
                kelvin: s.temperature.value() as u32,
            }));
        });
        let weak = Rc::downgrade(self);
        self.temperature.connect_value_changed(move |value| {
            let Some(s) = weak.upgrade().filter(|s| !s.syncing.get()) else {
                return;
            };
            let kelvin = value.value() as u32;
            s.temperature_label.set_text(&format!("{kelvin} K"));
            if s.night_switch.is_active() {
                s.submit(Work::Night(NightLight {
                    enabled: true,
                    kelvin,
                }));
            }
        });
        let weak = Rc::downgrade(self);
        self.awake.connect_active_notify(move |switch| {
            let Some(s) = weak.upgrade().filter(|s| !s.syncing.get()) else {
                return;
            };
            if switch.is_active() {
                s.submit(Work::Awake);
            } else {
                s.inhibitor.borrow_mut().take();
                s.queue
                    .borrow_mut()
                    .retain(|work| !matches!(work, Work::Awake));
            }
        });
        let weak = Rc::downgrade(self);
        self.keyboard_level.connect_value_changed(move |value| {
            let Some(s) = weak.upgrade().filter(|s| !s.syncing.get()) else {
                return;
            };
            let Some(device) = s.keyboard.borrow().clone() else {
                return;
            };
            let raw = value.value() as u32;
            s.render_keyboard_level(&device, raw);
            s.submit(Work::Keyboard(device, raw));
        });
        let weak = Rc::downgrade(self);
        self.keyboard_button.connect_clicked(move |_| {
            let Some(s) = weak.upgrade() else { return };
            let Some(max) = s.keyboard.borrow().as_ref().map(|device| device.max) else {
                return;
            };
            let current = s.keyboard_level.value() as u32;
            let target = if current > 0 {
                s.keyboard_previous.set(current);
                0
            } else {
                let previous = s.keyboard_previous.get();
                if previous == 0 {
                    max
                } else {
                    previous.min(max)
                }
            };
            s.keyboard_level.set_value(f64::from(target));
        });
        for &(mode, ref button) in &self.appearance_buttons {
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                let Some(s) = weak.upgrade() else { return };
                s.render_appearance(mode);
                s.submit(Work::Appearance(mode));
            });
        }
        if let Some(settings) = &self.settings {
            let weak = Rc::downgrade(self);
            settings.connect_changed(Some(appearance::KEY), move |settings, _| {
                let Some(s) = weak.upgrade() else { return };
                if let Some((_, previous)) = s.appearance.borrow().as_ref()
                    && previous != settings.string(appearance::KEY).as_str()
                {
                    s.submit(Work::SystemAppearance(
                        settings.string(appearance::KEY).into(),
                    ));
                }
            });
            let _ = settings.string(appearance::KEY);
        }
        if let Ok(cache) = crate::workflows::runtime::cache()
            && let Ok(monitor) = gio::File::for_path(cache.join(".hyprsunset_state"))
                .monitor_file(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)
        {
            let weak = Rc::downgrade(self);
            monitor.connect_changed(move |_, _, _, event| {
                if matches!(
                    event,
                    gio::FileMonitorEvent::ChangesDoneHint | gio::FileMonitorEvent::Deleted
                ) && let Some(s) = weak.upgrade().filter(|s| s.night_supported.get())
                {
                    s.submit(Work::ReadNight);
                }
            });
            self.watchers.borrow_mut().push(monitor);
        }
        if let Ok(monitor) = gio::File::for_path("/sys/class/leds")
            .monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)
        {
            let weak = Rc::downgrade(self);
            monitor.connect_changed(move |_, file, _, event| {
                if matches!(
                    event,
                    gio::FileMonitorEvent::Created | gio::FileMonitorEvent::Deleted
                ) && file
                    .basename()
                    .is_some_and(|n| n.to_string_lossy().contains("kbd_backlight"))
                    && let Some(s) = weak.upgrade()
                {
                    s.submit(Work::KeyboardProbe);
                }
            });
            self.watchers.borrow_mut().push(monitor);
        }
    }

    pub fn refresh_displays(self: &Rc<Self>, hardware_changed: bool) {
        self.submit(Work::Displays {
            probe_night_light: hardware_changed,
        });
    }

    pub fn select_monitor(self: &Rc<Self>, port: &str) {
        self.refresh_blur();
        if self.port.borrow().as_str() != port {
            self.port.replace(port.into());
            self.render_displays();
        }
        if self.night_supported.get() {
            self.submit(Work::ReadNight);
        }
        let path = self
            .keyboard
            .borrow()
            .as_ref()
            .map(|device| device.path.clone());
        if let Some(path) = path {
            self.submit(Work::ReadKeyboard(path));
        }
    }

    fn submit(self: &Rc<Self>, work: Work) {
        {
            let mut queue = self.queue.borrow_mut();
            if matches!(work, Work::SystemAppearance(_))
                && queue.iter().any(|w| matches!(w, Work::Appearance(_)))
            {
                return;
            }
            if let Work::Displays {
                probe_night_light: new,
            } = work
                && let Some(Work::Displays { probe_night_light }) = queue
                    .iter_mut()
                    .find(|w| matches!(w, Work::Displays { .. }))
            {
                *probe_night_light |= new;
                return;
            }
            let kind = std::mem::discriminant(&work);
            queue.retain(|queued| match (&work, queued) {
                (Work::Scale(port, _), Work::Scale(other, _))
                | (Work::RefreshRate(port, _), Work::RefreshRate(other, _)) => port != other,
                _ => std::mem::discriminant(queued) != kind,
            });
            queue.push_back(work);
        }
        if self.running.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            loop {
                let Some(s) = weak.upgrade() else { return };
                let work = s.queue.borrow_mut().pop_front();
                let Some(work) = work else {
                    s.running.set(false);
                    return;
                };
                if let Work::SystemAppearance(scheme) = &work
                    && s.appearance
                        .borrow()
                        .as_ref()
                        .is_some_and(|(_, actual)| actual == scheme)
                {
                    continue;
                }
                let keyboard_path = match &work {
                    Work::ReadKeyboard(path) => Some(path.as_path()),
                    Work::Keyboard(device, _) => Some(device.path.as_path()),
                    _ => None,
                };
                if let Some(path) = keyboard_path
                    && s.keyboard
                        .borrow()
                        .as_ref()
                        .is_none_or(|device| device.path != path)
                {
                    continue;
                }
                drop(s);
                let execution = work.clone();
                let update = gio::spawn_blocking(move || execution.execute()).await;
                if let Some(s) = weak.upgrade() {
                    let update = update.unwrap_or_else(|_| Update {
                        error: Some("Quick Settings worker stopped".into()),
                        ..Update::default()
                    });
                    s.complete(work, update);
                }
            }
        });
    }

    fn complete(self: &Rc<Self>, work: Work, update: Update) {
        self.syncing.set(true);
        let queued = |kind: &Work| {
            self.queue
                .borrow()
                .iter()
                .any(|w| std::mem::discriminant(w) == std::mem::discriminant(kind))
        };
        if let Some(blur) = update.blur {
            if !queued(&Work::BlurEnabled(false)) {
                self.blur.set_active(blur.enabled);
                self.blur.set_sensitive(true);
            }
            if !queued(&Work::BlurSize(0)) {
                self.strength.set_value(blur.size.into());
            }
            // GTK 4 requests a native Wayland blur region for these layer
            // surfaces. Hyprland supplies the kernel and the global switch.
            if self.rendered_blur.replace(Some(blur)) != Some(blur) {
                let filter = if blur.size > 0 {
                    format!("blur({}px)", blur.size)
                } else {
                    "none".into()
                };
                self.background_css.load_from_string(&format!(
                    "window.arch-notify-surface {{ backdrop-filter: {filter}; }}"
                ));
            }
        }
        if let Some(opacity) = update.opacity
            && !queued(&Work::Opacity(0))
        {
            self.opacity.set_value(opacity.into());
        }
        if update.blur.is_some() || update.opacity.is_some() {
            self.render_values();
        }
        if let Some(supported) = update.night_supported {
            self.night_supported.set(supported);
        }
        if let Some(state) = update.night {
            self.night.set(Some(state));
        }
        if self.night_supported.get()
            && let Some(state) = self.night.get()
        {
            self.night_row.set_visible(true);
            if !queued(&Work::Night(state)) {
                self.night_switch.set_active(state.enabled);
                self.temperature.set_value(f64::from(state.kelvin));
                self.temperature_label
                    .set_text(&format!("{} K", state.kelvin));
                self.temperature_section.set_reveal_child(state.enabled);
            }
        } else {
            self.night_row.set_visible(false);
            self.temperature_section.set_reveal_child(false);
        }
        if matches!(work, Work::Awake) {
            if self.awake.is_active() {
                self.inhibitor.replace(update.inhibitor);
            }
            self.awake.set_active(self.inhibitor.borrow().is_some());
        }
        if let Some(device) = update.keyboard {
            let path = device.as_ref().map(|device| device.path.as_path());
            if self
                .keyboard
                .borrow()
                .as_ref()
                .map(|device| device.path.as_path())
                != path
            {
                self.keyboard_previous.set(0);
                self.watch_keyboard(path);
            }
            self.keyboard_section.set_reveal_child(device.is_some());
            if let Some(device) = device.as_ref() {
                if device.current > 0 {
                    self.keyboard_previous.set(device.current);
                }
                if !queued(&Work::Keyboard(device.clone(), 0)) {
                    self.keyboard_level.set_upper(f64::from(device.max));
                    self.keyboard_level.widget.update_property(&[
                        gtk4::accessible::Property::ValueMax(f64::from(device.max)),
                    ]);
                    self.keyboard_level.set_value(f64::from(device.current));
                    self.render_keyboard_level(device, device.current);
                }
            }
            self.keyboard.replace(device);
        }
        if let Some(state) = update.appearance {
            if !queued(&Work::Appearance(state.0)) {
                self.render_appearance(state.0);
            }
            self.appearance.replace(Some(state));
        }
        if let Some(monitors) = update.monitors {
            if self.port.borrow().is_empty()
                && let Some(focused) = monitors.iter().find(|monitor| monitor["focused"] == true)
                && let Some(port) = focused["name"].as_str()
            {
                self.port.replace(port.into());
            }
            self.monitors.replace(monitors);
            self.render_displays();
        }
        if matches!(work, Work::Keyboard(..))
            && update.error.is_none()
            && let Some(s) = self.sounds.get().and_then(std::rc::Weak::upgrade)
        {
            s.play("keyboard-backlight");
        }
        let widget: Option<&gtk4::Widget> = match work {
            Work::ReadBlur | Work::BlurEnabled(_) => Some(self.blur.upcast_ref()),
            Work::BlurSize(_) => Some(self.strength.widget.upcast_ref()),
            Work::Opacity(_) => Some(self.opacity.widget.upcast_ref()),
            Work::Night(_) => Some(self.night_switch.upcast_ref()),
            Work::Awake => Some(self.awake.upcast_ref()),
            Work::Scale(..) => Some(self.scale.button.upcast_ref()),
            Work::RefreshRate(..) => Some(self.rate.button.upcast_ref()),
            Work::Keyboard(..) => Some(self.keyboard_level.widget.upcast_ref()),
            Work::Appearance(_) | Work::SystemAppearance(_) => {
                Some(self.appearance_row.upcast_ref())
            }
            _ => None,
        };
        if let Some(widget) = widget {
            widget.set_tooltip_text(update.error.as_deref());
            if let Some(error) = update.error {
                eprintln!("Quick Settings: {error}");
            }
        }
        self.syncing.set(false);
    }

    fn render_appearance(&self, active: Appearance) {
        for (mode, button) in &self.appearance_buttons {
            if *mode == active {
                button.add_css_class("active");
            } else {
                button.remove_css_class("active");
            }
            button.update_state(&[gtk4::accessible::State::Pressed(if *mode == active {
                gtk4::AccessibleTristate::True
            } else {
                gtk4::AccessibleTristate::False
            })]);
        }
    }

    fn render_keyboard_level(&self, device: &Keyboard, level: u32) {
        self.keyboard_label
            .set_text(&format!("{}%", device.percent(level)));
        self.keyboard_button
            .update_state(&[gtk4::accessible::State::Pressed(if level > 0 {
                gtk4::AccessibleTristate::True
            } else {
                gtk4::AccessibleTristate::False
            })]);
    }

    fn watch_keyboard(self: &Rc<Self>, path: Option<&Path>) {
        if let Some(old) = self.keyboard_watch.take() {
            old.cancel();
        }
        let Some(path) = path else { return };
        let Ok(watch) = gio::File::for_path(path)
            .monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)
        else {
            return;
        };
        watch.set_rate_limit(0);
        let weak = Rc::downgrade(self);
        let path = path.to_owned();
        watch.connect_changed(move |_, file, _, event| {
            // Userspace writes and hardware-originated changes have separate LED attributes.
            if event == gio::FileMonitorEvent::Changed
                && file.basename().is_some_and(|name| {
                    matches!(name.to_str(), Some("brightness" | "brightness_hw_changed"))
                })
                && let Some(s) = weak.upgrade()
            {
                s.submit(Work::ReadKeyboard(path.clone()));
            }
        });
        self.keyboard_watch.replace(Some(watch));
    }

    fn render_displays(self: &Rc<Self>) {
        let port = self.port.borrow();
        let monitors = self.monitors.borrow();
        let monitor = monitors
            .iter()
            .find(|m| m["name"].as_str() == Some(port.as_str()));
        let scale = monitor.and_then(|m| m["scale"].as_f64());
        self.scale_row.set_visible(scale.is_some());
        let (Some(scale), Some(monitor)) = (scale, monitor) else {
            self.rate_row.set_visible(false);
            return;
        };
        let display_scale = |factor: f64| {
            format!("{factor:.3}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_owned()
                + "x"
        };
        let choices: Vec<_> = [1.0, 1.2, 1.25, 1.5, 1.75, 2.0]
            .into_iter()
            .filter(|factor| displays::valid_scale(monitor, *factor))
            .map(display_scale)
            .collect();
        let weak = Rc::downgrade(self);
        self.scale.set_choices(&choices, move |value| {
            let Some(s) = weak.upgrade() else { return };
            let Ok(scale) = value.trim_end_matches('x').parse() else {
                return;
            };
            s.scale.close();
            s.scale.show_choice(&value);
            s.submit(Work::Scale(s.port.borrow().clone(), scale));
        });
        self.scale.button.set_sensitive(!choices.is_empty());
        let pending = self.queue.borrow().iter().find_map(|work| match work {
            Work::Scale(output, scale) if output == port.as_str() => Some(*scale),
            _ => None,
        });
        self.scale
            .show_choice(&display_scale(pending.unwrap_or(scale)));

        let modes = displays::refresh_modes(monitor);
        self.rate_row.set_visible(modes.len() > 1);
        if modes.len() <= 1 {
            return;
        }
        fn rate(mode: &str) -> &str {
            mode.split_once('@').map_or("", |(_, rate)| rate)
        }
        let choices: Vec<_> = modes
            .iter()
            .map(|mode| format!("{} Hz", rate(mode)))
            .collect();
        let weak = Rc::downgrade(self);
        self.rate.set_choices(&choices, move |value| {
            let Some(s) = weak.upgrade() else { return };
            let port = s.port.borrow().clone();
            let monitors = s.monitors.borrow();
            let Some(monitor) = monitors.iter().find(|m| m["name"].as_str() == Some(&port)) else {
                return;
            };
            let Some(mode) = displays::refresh_modes(monitor)
                .into_iter()
                .find(|mode| rate(mode) == value.trim_end_matches(" Hz"))
            else {
                return;
            };
            s.rate.close();
            s.rate.show_choice(&value);
            s.submit(Work::RefreshRate(port, mode.to_owned()));
        });
        let queued = self.queue.borrow();
        if let Some(next) = queued.iter().find_map(|work| match work {
            Work::RefreshRate(output, mode) if output == port.as_str() => Some(mode),
            _ => None,
        }) {
            self.rate.show_choice(&format!("{} Hz", rate(next)));
        } else if let Some(current) = monitor["refreshRate"].as_f64() {
            self.rate.show_choice(&format!("{current:.2} Hz"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires live Hyprland and isolated XDG_STATE_HOME"]
    fn gtk_system_blur_round_trip() {
        gtk4::init().unwrap();
        assert!(std::env::var_os("XDG_STATE_HOME").is_some());
        let original = Blur::current().unwrap();
        struct Restore(Blur);
        impl Drop for Restore {
            fn drop(&mut self) {
                let _ = Blur::change(|value| *value = self.0);
            }
        }
        let _restore = Restore(original);
        let controls = SystemControls::new();
        let context = glib::MainContext::default();
        let settle = || {
            let start = std::time::Instant::now();
            while controls.running.get() {
                while context.pending() {
                    context.iteration(false);
                }
                std::thread::sleep(std::time::Duration::from_millis(3));
                assert!(start.elapsed().as_secs() < 6);
            }
        };
        settle();
        assert_eq!(controls.blur.is_active(), original.enabled);
        assert_eq!(controls.strength.value() as u8, original.size.min(40));
        controls.blur.set_active(true);
        controls.strength.set_value(0.);
        controls.strength.set_value(40.);
        settle();
        assert_eq!(Blur::current().unwrap().size, 40);
        controls.blur.set_active(false);
        settle();
        assert!(!Blur::current().unwrap().enabled);
        assert!(!controls.strength.widget.is_sensitive());
        assert!(controls.opacity.widget.is_sensitive());
        Blur::change(|b| {
            b.enabled = true;
            b.size = 7;
        })
        .unwrap();
        controls.refresh_blur();
        settle();
        assert!(controls.blur.is_active());
        assert_eq!(controls.strength_label.text(), "7 px");
        drop(controls);
        assert_eq!(Blur::current().unwrap().size, 7);
    }

    #[test]
    #[ignore = "requires live Hyprland, Hyprsunset, logind, and an isolated XDG_STATE_HOME"]
    fn gtk_system_controls_round_trip() {
        gtk4::init().unwrap();
        let app = gtk4::Application::builder()
            .application_id("org.arch.QuickSettingsControlsTest")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gio::Cancellable::NONE).unwrap();
        let controls = SystemControls::new();
        let context = glib::MainContext::default();
        let settle = || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while controls.running.get() && std::time::Instant::now() < deadline {
                while context.pending() {
                    context.iteration(false);
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            assert!(
                !controls.running.get(),
                "backend operation did not complete"
            );
        };
        settle();
        assert!(controls.night_supported.get());
        assert!(
            !night_light::read().unwrap().enabled,
            "start with Night Light off"
        );

        struct NightRestore;
        impl Drop for NightRestore {
            fn drop(&mut self) {
                let _ = night_light::set(NightLight {
                    enabled: false,
                    kelvin: 4500,
                });
            }
        }
        let _night_restore = NightRestore;
        controls.night_switch.set_active(true);
        settle();
        assert!(night_light::read().unwrap().enabled);
        for kelvin in [5200.0, 3000.0, 4700.0] {
            controls.temperature.set_value(kelvin);
        }
        settle();
        assert_eq!(night_light::read().unwrap().kelvin, 4700);
        assert_eq!(controls.temperature_label.text(), "4700 K");
        controls.night_switch.set_active(false);
        settle();
        assert_eq!(
            night_light::read().unwrap(),
            NightLight {
                enabled: false,
                kelvin: 4700
            }
        );

        controls.awake.set_active(true);
        settle();
        assert!(controls.inhibitor.borrow().is_some());
        controls.awake.set_active(false);
        assert!(controls.inhibitor.borrow().is_none());

        if let Ok(output) = std::env::var("ARCH_QUICK_TEST_OUTPUT") {
            assert!(std::env::var_os("DP_MONITORS_LUA").is_some());
            controls.select_monitor(&output);
            settle();
            let before = controls.monitors.borrow().clone();
            let monitor = before.iter().find(|m| m["name"] == output).unwrap();
            let old = monitor["scale"].as_f64().unwrap();
            let new = [1.25, 1.2, 1.5, 1.0]
                .into_iter()
                .find(|scale| *scale != old && displays::valid_scale(monitor, *scale))
                .unwrap();
            struct ScaleRestore(String, f64);
            impl Drop for ScaleRestore {
                fn drop(&mut self) {
                    let _ = displays::set_monitor(&self.0, MonitorChange::Scale(self.1));
                }
            }
            let _restore = ScaleRestore(output.clone(), old);
            let choice = format!("{new}x");
            let row = (0..)
                .map_while(|i| controls.scale.list.row_at_index(i))
                .find(|row| {
                    row.child()
                        .and_downcast::<gtk4::Label>()
                        .is_some_and(|label| label.text() == choice)
                })
                .unwrap();
            row.emit_activate();
            settle();
            let after = controls.monitors.borrow();
            let changed = after.iter().find(|m| m["name"] == output).unwrap();
            assert_eq!(changed["scale"], new);
            for key in ["width", "height", "x", "y", "transform", "refreshRate"] {
                assert_eq!(monitor[key], changed[key], "{key}");
            }
            for other in before.iter().filter(|m| m["name"] != output) {
                let same = after.iter().find(|m| m["name"] == other["name"]).unwrap();
                assert_eq!(same["scale"], other["scale"]);
            }
        }

        let keyboard = controls.keyboard.borrow().clone();
        assert_eq!(
            controls.keyboard_section.reveals_child(),
            keyboard.is_some()
        );
        if keyboard.is_none() {
            assert_eq!(
                controls
                    .keyboard_section
                    .measure(gtk4::Orientation::Vertical, -1)
                    .1,
                0
            );
        }
        if let Some(keyboard) = keyboard {
            struct KeyboardRestore(Keyboard);
            impl Drop for KeyboardRestore {
                fn drop(&mut self) {
                    let _ = self.0.set(self.0.current);
                }
            }
            let _restore = KeyboardRestore(keyboard.clone());
            controls.keyboard_level.set_value(1.0);
            settle();
            assert_eq!(Keyboard::read(keyboard.path.clone()).unwrap().current, 1);

            controls.keyboard_button.emit_clicked();
            settle();
            assert_eq!(Keyboard::read(keyboard.path.clone()).unwrap().current, 0);
            controls.keyboard_button.emit_clicked();
            settle();
            assert_eq!(Keyboard::read(keyboard.path.clone()).unwrap().current, 1);

            let controllers = controls.keyboard_level.widget.observe_controllers();
            let scroll = (0..controllers.n_items())
                .find_map(|index| {
                    controllers
                        .item(index)
                        .and_downcast::<gtk4::EventControllerScroll>()
                })
                .unwrap();
            scroll.emit_by_name::<bool>("scroll", &[&0.0_f64, &1.0_f64]);
            settle();
            assert_eq!(Keyboard::read(keyboard.path).unwrap().current, 0);
        }
    }
}
