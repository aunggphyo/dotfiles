//! Waybar-only GTK 3 module. GTK acknowledges popup leases after cancelling tips.
//! All GTK pointers and callbacks stay on GTK's main thread. Rust owns the state.
#[path = "../../common/font_weight.rs"]
mod font_weight;
mod gtk3;
mod running_apps;
mod tray;
mod tray_icons;
use gtk3::*;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ffi::{CStr, CString, c_char, c_int, c_uint},
    ptr::null_mut,
    rc::Rc,
};

const MODULES: [&str; 7] = [
    "custom-notifications",
    "custom-quick_settings",
    "custom-battery",
    "clock",
    "custom-power",
    "custom-network_popup",
    "custom-bluetooth_popup",
];
const XML: &CStr = c"<node><interface name='org.arch.Waybar.Tooltips'><method name='Acquire'><arg type='s' direction='in'/><arg type='u' direction='out'/></method><method name='Release'><arg type='u' direction='in'/></method></interface></node>";
const IFACE: &CStr = c"org.arch.Waybar.Tooltips";
const PATH: &CStr = c"/org/arch/Waybar/Tooltips";
const DATA: &CStr = c"arch-tooltip";

struct Tip {
    widget: Ptr,
    module: &'static str,
    wanted: Cell<bool>,
    fresh: Cell<bool>,
    changing: Cell<bool>,
    entered: Cell<bool>,
}
struct Lease {
    owner: String,
    module: String,
}
#[derive(Default)]
struct State {
    initialized: bool,
    tips: Vec<Rc<Tip>>,
    leases: HashMap<u32, Lease>,
    serial: u32,
}
thread_local! { static STATE: RefCell<State> = RefCell::new(State::default()); }

fn tips() -> Vec<Rc<Tip>> {
    STATE.with(|state| state.borrow().tips.clone())
}
fn held(module: &str) -> bool {
    STATE.with(|state| {
        state
            .borrow()
            .leases
            .values()
            .any(|lease| lease.module == module)
    })
}
impl Tip {
    fn surface_only(&self) -> bool {
        matches!(
            self.module,
            "custom-network_popup" | "custom-bluetooth_popup"
        )
    }
    fn apply(&self) {
        self.changing.set(true);
        // SAFETY: the state retains this tip only until the widget's weak notify.
        unsafe {
            let open = held(self.module);
            // GTK 3 cannot select an ancestor from a descendant's popup state.
            let mut surface = self.widget;
            while !surface.is_null() {
                if gtk_style_context_has_class(
                    gtk_widget_get_style_context(surface),
                    c"standalone".as_ptr(),
                ) != 0
                {
                    surface_class(surface, c"popup-open", open);
                    break;
                }
                surface = gtk_widget_get_parent(surface);
            }
            if surface.is_null() {
                let class = if self.module == "clock" {
                    c"calendar-open"
                } else {
                    c"popup-open"
                };
                surface_class(self.widget, class, open);
            }
            // Connectivity already owns its tooltips. Only mirror its existing
            // popup lease, without changing event handling or tooltip state.
            if self.surface_only() {
                self.changing.set(false);
                return;
            }
            gtk_widget_set_has_tooltip(
                self.widget,
                (self.wanted.get() && !self.fresh.get() && !open).into(),
            );
        }
        self.changing.set(false);
    }
    fn crossing(&self, kind: c_int, mode: c_int) {
        self.entered.set(kind == ENTER && mode == NORMAL);
    }
    fn motion(&self) {
        // A popup disappearing can synthesize ENTER under a stationary pointer.
        if self.fresh.get() && self.entered.get() && !held(self.module) {
            self.fresh.set(false);
            self.apply();
        }
    }
}
fn refresh() {
    for tip in tips() {
        tip.apply();
    }
}
fn acquire(owner: String, module: String) -> u32 {
    let token = STATE.with(|state| {
        let mut state = state.borrow_mut();
        loop {
            state.serial = state.serial.wrapping_add(1);
            if state.serial != 0 && !state.leases.contains_key(&state.serial) {
                break;
            }
        }
        let token = state.serial;
        state.leases.insert(
            token,
            Lease {
                owner,
                module: module.clone(),
            },
        );
        token
    });
    for tip in tips() {
        if tip.module == module {
            tip.fresh.set(true);
            tip.entered.set(false);
        }
    }
    refresh();
    cancel_tooltip();
    token
}
fn release(owner: &str, token: u32) {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        if state
            .leases
            .get(&token)
            .is_some_and(|lease| lease.owner == owner)
        {
            state.leases.remove(&token);
        }
    });
    refresh();
}
fn owner_gone(owner: &str) {
    STATE.with(|state| {
        state
            .borrow_mut()
            .leases
            .retain(|_, lease| lease.owner != owner)
    });
    refresh();
}

// Signal data points to a tip owned by State. Clone its Rc before invoking GTK,
// so reentrant notifications or widget destruction cannot free an active tip.
fn tip_by_data(data: Ptr) -> Option<Rc<Tip>> {
    STATE.with(|state| {
        state
            .borrow()
            .tips
            .iter()
            .find(|tip| Rc::as_ptr(tip).cast_mut().cast() == data)
            .cloned()
    })
}
// SAFETY: connect_object retains the label for the signal invocation and
// disconnects input callbacks automatically when that label is destroyed.
unsafe fn tip_for(label: Ptr) -> Option<Rc<Tip>> {
    tip_by_data(unsafe { g_object_get_data(label, DATA.as_ptr()) })
}
unsafe extern "C" fn changed(_: Ptr, _: Ptr, data: Ptr) {
    let Some(tip) = tip_by_data(data) else {
        return;
    };
    if tip.changing.get() {
        return;
    }
    let requested = unsafe { gtk_widget_get_has_tooltip(tip.widget) != 0 };
    // Nested notify can be queued until the original notification finishes.
    // Do not treat our forced FALSE as a change to the configured preference.
    if !requested && (tip.fresh.get() || held(tip.module)) {
        return;
    }
    tip.wanted.set(requested);
    tip.apply();
}
unsafe extern "C" fn crossing(_: Ptr, event: *const Crossing, label: Ptr) -> c_int {
    unsafe {
        if let Some(tip) = tip_for(label) {
            tip.crossing((*event).kind, (*event).mode);
        }
    }
    0
}
unsafe extern "C" fn motion(_: Ptr, _: Ptr, label: Ptr) -> c_int {
    unsafe {
        if let Some(tip) = tip_for(label) {
            tip.motion();
        }
    }
    0
}
unsafe extern "C" fn click(_: Ptr, _: Ptr, label: Ptr) -> c_int {
    let Some(tip) = (unsafe { tip_for(label) }) else {
        return 0;
    };
    tip.fresh.set(true);
    tip.apply();
    0
}
unsafe extern "C" fn forgotten(data: Ptr, _: Ptr) {
    STATE.with(|state| {
        state
            .borrow_mut()
            .tips
            .retain(|tip| Rc::as_ptr(tip).cast_mut().cast() != data)
    });
}
/// Erase a callback's signature for GCallback. Each caller supplies the exact
/// signature required by its named GTK signal; GTK restores it when invoking.
unsafe fn callback(function: *const ()) -> Option<Callback> {
    Some(unsafe { std::mem::transmute::<*const (), Callback>(function) })
}
// Waybar packs each module in an event box. Hide that direct layout child
// so GTK also removes its input region and the adjacent GtkBox spacing.
const WATCHED: &CStr = c"arch-visibility";

unsafe extern "C" fn count_visible(child: Ptr, data: Ptr) {
    unsafe { *data.cast::<bool>() |= gtk_widget_get_visible(child) != 0 }
}

unsafe extern "C" fn sync_visibility(_: Ptr, _: Ptr, content: Ptr) {
    // The signal connection is tied to content's lifetime. Look up the
    // wrapper again because GTK can detach children during a bar reload.
    unsafe {
        let mut wrapper = gtk_widget_get_parent(content);
        if wrapper.is_null() {
            return;
        }
        let visible = if g_type_check_instance_is_a(content, gtk_label_get_type()) != 0 {
            wrapper = gtk_widget_get_parent(wrapper);
            let title = CStr::from_ptr(gtk_label_get_text(content)).to_string_lossy();
            let style = gtk_widget_get_style_context(content);
            if font_weight::needs_medium(&title) {
                gtk_style_context_add_class(style, c"medium-fallback".as_ptr());
            } else {
                gtk_style_context_remove_class(style, c"medium-fallback".as_ptr());
            }
            !title.trim().is_empty()
        } else {
            // Waybar already hides the tray event box for filtered/passive
            // items. Respect that decision even when its icons still exist.
            let mut any = false;
            gtk_container_foreach(content, count_visible, (&raw mut any).cast());
            any
        };
        if !wrapper.is_null() && g_type_check_instance_is_a(wrapper, gtk_event_box_get_type()) != 0
        {
            gtk_widget_set_visible(wrapper, visible.into());
        }
    }
}

// Use a one-em logical line so mixed fallback runs have room for different
// baselines without growing the GTK allocation. The box still provides its
// full content height for painting the unscaled, shaped text.
unsafe fn configure_title_label(label: Ptr) {
    unsafe {
        gtk_label_set_yalign(label, 0.5);
        let style = gtk_widget_get_style_context(label);
        let mut font_px: f64 = 0.0;
        gtk_style_context_get(
            style,
            gtk_style_context_get_state(style),
            c"font-size".as_ptr(),
            &raw mut font_px,
            std::ptr::null::<c_char>(),
        );
        const PANGO_SCALE: f64 = 1024.0;
        let height = (font_px * PANGO_SCALE).round().max(1.0) as c_int;
        let current = gtk_label_get_attributes(label);
        let attributes = if current.is_null() {
            pango_attr_list_new()
        } else {
            pango_attr_list_copy(current)
        };
        pango_attr_list_change(attributes, pango_attr_line_height_new_absolute(height));
        gtk_label_set_attributes(label, attributes);
        pango_attr_list_unref(attributes);
    }
}

unsafe extern "C" fn widget_attached(_: Ptr, _: c_uint, values: Ptr, _: Ptr) -> c_int {
    // The title must have its line metrics before the initial size request.
    // GTK emits this when the packed module enters or leaves the toplevel.
    unsafe {
        let widget = g_value_get_object(values);
        tray_icons::attach(widget);
        if g_type_check_instance_is_a(widget, gtk_label_get_type()) != 0 {
            let label = widget;
            let group = gtk_widget_get_parent(label);
            if !group.is_null() && CStr::from_ptr(gtk_widget_get_name(group)) == c"window" {
                let input = gtk_widget_get_parent(group);
                if !input.is_null() {
                    let outer = gtk_widget_get_parent(input);
                    if !outer.is_null() && CStr::from_ptr(gtk_widget_get_name(outer)) == c"controls"
                    {
                        configure_title_label(label);
                    }
                }
            }
        }
    }
    1
}

unsafe extern "C" fn watch_child(child: Ptr, group: Ptr) {
    unsafe {
        let (signal, content) = if CStr::from_ptr(gtk_widget_get_name(group)) == c"window" {
            if g_type_check_instance_is_a(child, gtk_label_get_type()) == 0 {
                return;
            }
            (c"notify::label", child)
        } else {
            (c"notify::visible", group)
        };
        g_signal_connect_object(
            child,
            signal.as_ptr(),
            callback(sync_visibility as *const ()),
            content,
            0,
        );
        if content == child {
            sync_visibility(null_mut(), null_mut(), content);
        }
    }
}

// A Waybar group has one event box per configured item. Count all children,
// including temporarily hidden ones, so a multi-item group never lights up.
unsafe extern "C" fn count_items(_: Ptr, data: Ptr) {
    unsafe { *data.cast::<usize>() += 1 }
}

unsafe fn surface_class(widget: Ptr, name: &CStr, enabled: bool) {
    unsafe {
        let style = gtk_widget_get_style_context(widget);
        if enabled {
            gtk_style_context_add_class(style, name.as_ptr());
        } else {
            gtk_style_context_remove_class(style, name.as_ptr());
        }
    }
}

unsafe extern "C" fn collect_flags(widget: Ptr, data: Ptr) {
    unsafe {
        *data.cast::<c_uint>() |= gtk_widget_get_state_flags(widget);
        if g_type_check_instance_is_a(widget, gtk_container_get_type()) != 0 {
            gtk_container_foreach(widget, collect_flags, data);
        }
    }
}

// Event boxes, content boxes and labels can receive different GTK states.
// Mirror them without changing GTK focus, event delivery or widget geometry.
unsafe extern "C" fn surface_state(_: Ptr, _: c_uint, group: Ptr) {
    unsafe {
        let mut flags: c_uint = 0;
        gtk_container_foreach(group, collect_flags, (&raw mut flags).cast());
        surface_class(group, c"item-hover", flags & PRELIGHT != 0);
        surface_class(group, c"item-focus", flags & FOCUSED != 0);
        surface_class(
            group,
            c"item-active",
            flags & (ACTIVE | CHECKED | SELECTED) != 0,
        );
    }
}

// GtkEventBox does not set ACTIVE like GtkButton. Observe its events without
// consuming them, including a popup taking the pointer grab during a press.
unsafe extern "C" fn surface_event(_: Ptr, event: Ptr, group: Ptr) -> c_int {
    unsafe {
        match *event.cast::<c_int>() {
            BUTTON_PRESS => surface_class(group, c"item-pressed", true),
            BUTTON_RELEASE | LEAVE | GRAB_BROKEN => surface_class(group, c"item-pressed", false),
            _ => {}
        }
    }
    0
}

unsafe extern "C" fn watch_surface_child(widget: Ptr, group: Ptr) {
    unsafe {
        g_signal_connect_object(
            widget,
            c"state-flags-changed".as_ptr(),
            callback(surface_state as *const ()),
            group,
            0,
        );
        if gtk_widget_get_parent(widget) == group {
            g_signal_connect_object(
                widget,
                c"event".as_ptr(),
                callback(surface_event as *const ()),
                group,
                0,
            );
        }
        if g_type_check_instance_is_a(widget, gtk_container_get_type()) != 0 {
            gtk_container_foreach(widget, watch_surface_child, group);
        }
    }
}

// Grouped GtkEventBoxes need press feedback on their own module only.
unsafe extern "C" fn watch_group_item(input: Ptr, _: Ptr) {
    unsafe {
        if g_type_check_instance_is_a(input, gtk_event_box_get_type()) != 0 {
            g_signal_connect_object(
                input,
                c"event".as_ptr(),
                callback(surface_event as *const ()),
                input,
                0,
            );
        }
    }
}

unsafe fn watch_container(widget: Ptr, name: &[u8]) {
    unsafe {
        if !matches!(name, b"window" | b"connectivity" | b"controls" | b"status")
            || g_type_check_instance_is_a(widget, gtk_container_get_type()) == 0
            || !g_object_get_data(widget, WATCHED.as_ptr()).is_null()
        {
            return;
        }
        g_object_set_data(widget, WATCHED.as_ptr(), widget);
        if matches!(name, b"controls" | b"status") {
            let mut count = 0usize;
            gtk_container_foreach(widget, count_items, (&raw mut count).cast());
            if count == 1 {
                surface_class(widget, c"standalone", true);
                gtk_container_foreach(widget, watch_surface_child, widget);
                surface_state(null_mut(), 0, widget);
            } else {
                gtk_container_foreach(widget, watch_group_item, null_mut());
            }
        }
        gtk_container_foreach(widget, watch_child, widget);
        if name != b"window" {
            sync_visibility(null_mut(), null_mut(), widget);
        }
    }
}

unsafe extern "C" fn scan(widget: Ptr, _: Ptr) {
    let name = unsafe { CStr::from_ptr(gtk_widget_get_name(widget)) }.to_bytes();
    unsafe {
        if gtk_style_context_has_class(
            gtk_widget_get_style_context(widget),
            c"running-applications".as_ptr(),
        ) == 0
        {
            watch_container(widget, name);
        }
        running_apps::scan(widget, name);
    }
    if let Some(&module) = MODULES.iter().find(|module| module.as_bytes() == name)
        && unsafe { g_object_get_data(widget, DATA.as_ptr()).is_null() }
    {
        let tip = Rc::new(Tip {
            widget,
            module,
            wanted: Cell::new(unsafe { gtk_widget_get_has_tooltip(widget) != 0 }),
            fresh: Cell::new(held(module)),
            changing: Cell::new(false),
            entered: Cell::new(false),
        });
        let data = Rc::as_ptr(&tip).cast_mut().cast();
        STATE.with(|state| state.borrow_mut().tips.push(tip.clone()));
        // SAFETY: GTK widgets, signal names, callback signatures and data match
        // their GTK 3 contracts. State owns Tip until the weak notify removes it.
        unsafe {
            g_object_set_data(widget, DATA.as_ptr(), data);
            g_object_weak_ref(widget, forgotten, data);
            if tip.surface_only() {
                tip.apply();
                return;
            }
            g_signal_connect_data(
                widget,
                c"notify::has-tooltip".as_ptr(),
                callback(changed as *const ()),
                data,
                None,
                0,
            );
            let mut input = gtk_widget_get_parent(widget);
            while !input.is_null()
                && g_type_check_instance_is_a(input, gtk_event_box_get_type()) == 0
            {
                input = gtk_widget_get_parent(input);
            }
            if !input.is_null() {
                gtk_widget_add_events(input, POINTER_EVENTS);
                for (signal, function) in [
                    (c"enter-notify-event", crossing as *const ()),
                    (c"leave-notify-event", crossing as *const ()),
                    (c"motion-notify-event", motion as *const ()),
                    (c"button-press-event", click as *const ()),
                ] {
                    g_signal_connect_object(input, signal.as_ptr(), callback(function), widget, 0);
                }
            }
        }
        tip.apply();
    }
    if unsafe { g_type_check_instance_is_a(widget, gtk_container_get_type()) != 0 } {
        unsafe {
            gtk_container_foreach(widget, scan, null_mut());
        }
    }
}
unsafe extern "C" fn mapped(_: Ptr, _: c_uint, values: Ptr, _: Ptr) -> c_int {
    unsafe {
        scan(g_value_get_object(values), null_mut());
    }
    1
}
fn cancel_tooltip() {
    // SAFETY: all objects come from GTK's active display, on GTK's main thread.
    // GDK owns the allocated event and the extra window ref until event_free.
    unsafe {
        let display = gdk_display_get_default();
        if display.is_null() {
            return;
        }
        let seat = gdk_display_get_default_seat(display);
        if seat.is_null() {
            return;
        }
        let pointer = gdk_seat_get_pointer(seat);
        if pointer.is_null() {
            return;
        }
        let window = gdk_device_get_window_at_position(pointer, null_mut(), null_mut());
        if window.is_null() {
            return;
        }
        let event = gdk_event_new(LEAVE);
        let crossing = &mut *event.cast::<Crossing>();
        crossing.window = g_object_ref(window);
        crossing.send_event = 1;
        crossing.time = 0;
        crossing.mode = NORMAL;
        crossing.detail = NONLINEAR;
        gdk_event_set_device(event, pointer);
        gdk_event_set_source_device(event, pointer);
        // GTK's normal LEAVE handling hides an existing tip and cancels a pending
        // popup_timeout_id, including when no tooltip window has appeared yet.
        gtk_main_do_event(event);
        gdk_event_free(event);
    }
}
unsafe fn string(pointer: *const c_char) -> String {
    unsafe { CStr::from_ptr(pointer) }
        .to_string_lossy()
        .into_owned()
}
unsafe fn child_string(args: Ptr, index: usize) -> String {
    unsafe {
        let child = g_variant_get_child_value(args, index);
        let value = string(g_variant_get_string(child, null_mut()));
        g_variant_unref(child);
        value
    }
}
unsafe extern "C" fn method(
    _: Ptr,
    sender: *const c_char,
    _: *const c_char,
    _: *const c_char,
    name: *const c_char,
    args: Ptr,
    invocation: Ptr,
    _: Ptr,
) {
    // SAFETY: GDBus validates method arguments against XML and retains them for
    // this call. Returned tuple children are floating references consumed by GLib.
    unsafe {
        let owner = string(sender);
        if CStr::from_ptr(name) == c"Acquire" {
            let token = acquire(owner, child_string(args, 0));
            let child = g_variant_new_uint32(token);
            g_dbus_method_invocation_return_value(invocation, g_variant_new_tuple(&child, 1));
        } else {
            let child = g_variant_get_child_value(args, 0);
            let token = g_variant_get_uint32(child);
            g_variant_unref(child);
            release(&owner, token);
            g_dbus_method_invocation_return_value(invocation, null_mut());
        }
    }
}
unsafe extern "C" fn owner_changed(
    _: Ptr,
    _: *const c_char,
    _: *const c_char,
    _: *const c_char,
    _: *const c_char,
    args: Ptr,
    _: Ptr,
) {
    if unsafe { child_string(args, 2).is_empty() } {
        owner_gone(&unsafe { child_string(args, 0) });
    }
}

/// GTK loads this entry point with its C ABI; all implementation code is Rust.
/// # Safety
/// Called by GTK 3 during initialization, on its main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gtk_module_init(_: Ptr, _: Ptr) {
    // GTK_MODULES is inherited by click commands; only Waybar owns this API.
    let waybar = std::fs::read_link("/proc/self/exe")
        .ok()
        .is_some_and(|exe| {
            exe.file_name()
                .is_some_and(|name| name == "waybar" || name == ".waybar-wrapped")
        });
    if !waybar && !cfg!(test) {
        return;
    }
    let first = STATE.with(|state| !std::mem::replace(&mut state.borrow_mut().initialized, true));
    if !first {
        return;
    }
    // SAFETY: GTK/GLib declarations mirror the public GTK 3 C ABI. The vtable
    // and hook callbacks live for the module lifetime. This bus ref and name
    // ownership intentionally live for Waybar's process lifetime as well.
    unsafe {
        g_type_class_ref(gtk_widget_get_type());
        g_signal_add_emission_hook(
            g_signal_lookup(c"map".as_ptr(), gtk_widget_get_type()),
            0,
            mapped,
            null_mut(),
            None,
        );
        g_signal_add_emission_hook(
            g_signal_lookup(c"hierarchy-changed".as_ptr(), gtk_widget_get_type()),
            0,
            widget_attached,
            null_mut(),
            None,
        );
        let bus = g_bus_get_sync(2, null_mut(), null_mut()); // G_BUS_TYPE_SESSION
        if bus.is_null() {
            return;
        }
        if waybar {
            tray::install(bus);
        }
        let info = g_dbus_node_info_new_for_xml(XML.as_ptr(), null_mut());
        if info.is_null() {
            return;
        }
        static VTABLE: VTable = VTable {
            method: Some(method),
            get_property: None,
            set_property: None,
            padding: [0; 8],
        };
        g_dbus_connection_register_object(
            bus,
            PATH.as_ptr(),
            g_dbus_node_info_lookup_interface(info, IFACE.as_ptr()),
            &VTABLE,
            null_mut(),
            None,
            null_mut(),
        );
        g_dbus_node_info_unref(info);
        let name = CString::new(format!("org.arch.Waybar.Tooltips.p{}", std::process::id()));
        if let Ok(name) = name {
            g_bus_own_name_on_connection(bus, name.as_ptr(), 0, None, None, null_mut(), None);
        }
        g_dbus_connection_signal_subscribe(
            bus,
            c"org.freedesktop.DBus".as_ptr(),
            c"org.freedesktop.DBus".as_ptr(),
            c"NameOwnerChanged".as_ptr(),
            c"/org/freedesktop/DBus".as_ptr(),
            std::ptr::null(),
            0,
            Some(owner_changed),
            null_mut(),
            None,
        );
    }
}

#[cfg(test)]
#[path = "../../../tests/waybar_tooltips.rs"]
mod tests;
