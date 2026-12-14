//! Minimal GTK 3 ABI boundary for the Waybar module. Kept separate from GTK 4.
#![allow(dead_code)]
use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};
pub type Ptr = *mut c_void;
pub type Callback = unsafe extern "C" fn();
pub type Method = unsafe extern "C" fn(
    Ptr,
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    Ptr,
    Ptr,
    Ptr,
);
pub type Signal =
    unsafe extern "C" fn(Ptr, *const c_char, *const c_char, *const c_char, *const c_char, Ptr, Ptr);

// Public GdkEventCrossing layout from GTK 3's gdkevents.h; event allocation and
// ownership remain with GDK. gboolean/enums are C int, send_event is gint8.
#[repr(C)]
pub struct Crossing {
    pub kind: c_int,
    pub window: Ptr,
    pub send_event: i8,
    pub subwindow: Ptr,
    pub time: u32,
    pub x: f64,
    pub y: f64,
    pub x_root: f64,
    pub y_root: f64,
    pub mode: c_int,
    pub detail: c_int,
    pub focus: c_int,
    pub state: c_uint,
}
#[repr(C)]
pub struct VTable {
    pub method: Option<Method>,
    pub get_property: Option<Callback>,
    pub set_property: Option<Callback>,
    pub padding: [usize; 8],
}
pub const ACTIVE: c_uint = 1 << 0;
pub const PRELIGHT: c_uint = 1 << 1;
pub const SELECTED: c_uint = 1 << 2;
pub const FOCUSED: c_uint = 1 << 5;
pub const CHECKED: c_uint = 1 << 11;
pub const BUTTON_PRESS: c_int = 4;
pub const BUTTON_RELEASE: c_int = 7;
pub const GRAB_BROKEN: c_int = 35;
pub const ENTER: c_int = 10;
pub const LEAVE: c_int = 11;
pub const NORMAL: c_int = 0;
pub const NONLINEAR: c_int = 3;
pub const POINTER_EVENTS: c_int = (1 << 2) | (1 << 12) | (1 << 13);

#[link(name = "gtk-3")]
unsafe extern "C" {
    pub fn gtk_widget_get_style_context(widget: Ptr) -> Ptr;
    pub fn gtk_style_context_get_state(context: Ptr) -> c_uint;
    pub fn gtk_style_context_get(context: Ptr, state: c_uint, ...);
    pub fn gtk_style_context_add_class(context: Ptr, class: *const c_char);
    pub fn gtk_style_context_remove_class(context: Ptr, class: *const c_char);
    #[cfg(test)]
    pub fn gtk_widget_set_state_flags(widget: Ptr, flags: c_uint, clear: c_int);
    #[cfg(test)]
    pub fn gtk_widget_unset_state_flags(widget: Ptr, flags: c_uint);
    pub fn gtk_widget_get_state_flags(widget: Ptr) -> c_uint;
    pub fn gtk_style_context_has_class(context: Ptr, class: *const c_char) -> c_int;
    pub fn gtk_widget_get_type() -> usize;
    pub fn gtk_label_get_type() -> usize;
    pub fn gtk_label_get_text(widget: Ptr) -> *const c_char;
    pub fn gtk_label_get_attributes(widget: Ptr) -> Ptr;
    pub fn gtk_label_set_attributes(widget: Ptr, attributes: Ptr);
    pub fn gtk_label_set_yalign(widget: Ptr, align: f32);
    pub fn gtk_widget_get_visible(widget: Ptr) -> c_int;
    pub fn gtk_widget_set_visible(widget: Ptr, visible: c_int);
    #[cfg(test)]
    pub fn gtk_label_set_text(widget: Ptr, text: *const c_char);
    pub fn gtk_event_box_get_type() -> usize;
    pub fn gtk_container_get_type() -> usize;
    pub fn gtk_widget_get_name(widget: Ptr) -> *const c_char;
    pub fn gtk_widget_get_parent(widget: Ptr) -> Ptr;
    pub fn gtk_widget_get_has_tooltip(widget: Ptr) -> c_int;
    pub fn gtk_widget_set_has_tooltip(widget: Ptr, enabled: c_int);
    pub fn gtk_widget_add_events(widget: Ptr, mask: c_int);
    pub fn gtk_container_foreach(widget: Ptr, callback: unsafe extern "C" fn(Ptr, Ptr), data: Ptr);
    pub fn gtk_main_do_event(event: Ptr);
    #[cfg(test)]
    pub fn gtk_init(argc: Ptr, argv: Ptr);
    #[cfg(test)]
    pub fn gtk_offscreen_window_new() -> Ptr;
    #[cfg(test)]
    pub fn gtk_box_new(orientation: c_int, spacing: c_int) -> Ptr;
    #[cfg(test)]
    pub fn gtk_event_box_new() -> Ptr;
    #[cfg(test)]
    pub fn gtk_label_new(text: *const c_char) -> Ptr;
    #[cfg(test)]
    pub fn gtk_container_add(container: Ptr, widget: Ptr);
    #[cfg(test)]
    pub fn gtk_widget_set_name(widget: Ptr, name: *const c_char);
    #[cfg(test)]
    pub fn gtk_widget_set_tooltip_text(widget: Ptr, text: *const c_char);
    #[cfg(test)]
    pub fn gtk_widget_get_tooltip_text(widget: Ptr) -> *mut c_char;
    #[cfg(test)]
    pub fn gtk_widget_show_all(widget: Ptr);
    #[cfg(test)]
    pub fn gtk_widget_destroy(widget: Ptr);
}
#[link(name = "gdk-3")]
unsafe extern "C" {
    pub fn gdk_display_get_default() -> Ptr;
    pub fn gdk_display_get_default_seat(display: Ptr) -> Ptr;
    pub fn gdk_seat_get_pointer(seat: Ptr) -> Ptr;
    pub fn gdk_device_get_window_at_position(device: Ptr, x: *mut c_int, y: *mut c_int) -> Ptr;
    pub fn gdk_event_new(kind: c_int) -> Ptr;
    pub fn gdk_event_set_device(event: Ptr, device: Ptr);
    pub fn gdk_event_set_source_device(event: Ptr, device: Ptr);
    pub fn gdk_event_free(event: Ptr);
}
#[link(name = "gobject-2.0")]
unsafe extern "C" {
    pub fn g_object_ref(object: Ptr) -> Ptr;
    pub fn g_object_unref(object: Ptr);
    pub fn g_object_get_data(object: Ptr, key: *const c_char) -> Ptr;
    pub fn g_object_set_data(object: Ptr, key: *const c_char, data: Ptr);
    pub fn g_object_weak_ref(object: Ptr, callback: unsafe extern "C" fn(Ptr, Ptr), data: Ptr);
    pub fn g_type_check_instance_is_a(instance: Ptr, kind: usize) -> c_int;
    pub fn g_type_class_ref(kind: usize) -> Ptr;
    pub fn g_value_get_object(value: Ptr) -> Ptr;
    pub fn g_signal_lookup(name: *const c_char, kind: usize) -> c_uint;
    pub fn g_signal_add_emission_hook(
        signal: c_uint,
        detail: c_uint,
        callback: unsafe extern "C" fn(Ptr, c_uint, Ptr, Ptr) -> c_int,
        data: Ptr,
        destroy: Option<Callback>,
    ) -> c_ulong;
    pub fn g_signal_connect_data(
        object: Ptr,
        signal: *const c_char,
        callback: Option<Callback>,
        data: Ptr,
        destroy: Option<Callback>,
        flags: c_uint,
    ) -> c_ulong;
    pub fn g_signal_connect_object(
        object: Ptr,
        signal: *const c_char,
        callback: Option<Callback>,
        data: Ptr,
        flags: c_uint,
    ) -> c_ulong;
}
#[link(name = "gio-2.0")]
unsafe extern "C" {
    pub fn g_bus_get_sync(kind: c_int, cancellable: Ptr, error: Ptr) -> Ptr;
    pub fn g_dbus_node_info_new_for_xml(xml: *const c_char, error: Ptr) -> Ptr;
    pub fn g_dbus_node_info_lookup_interface(info: Ptr, name: *const c_char) -> Ptr;
    pub fn g_dbus_node_info_unref(info: Ptr);
    pub fn g_dbus_connection_register_object(
        bus: Ptr,
        path: *const c_char,
        info: Ptr,
        vtable: *const VTable,
        data: Ptr,
        destroy: Option<Callback>,
        error: Ptr,
    ) -> c_uint;
    pub fn g_bus_own_name_on_connection(
        bus: Ptr,
        name: *const c_char,
        flags: c_uint,
        acquired: Option<Callback>,
        lost: Option<Callback>,
        data: Ptr,
        destroy: Option<Callback>,
    ) -> c_uint;
    pub fn g_dbus_connection_signal_subscribe(
        bus: Ptr,
        sender: *const c_char,
        interface: *const c_char,
        member: *const c_char,
        path: *const c_char,
        arg0: *const c_char,
        flags: c_uint,
        callback: Option<Signal>,
        data: Ptr,
        destroy: Option<Callback>,
    ) -> c_uint;
    pub fn g_dbus_method_invocation_return_value(invocation: Ptr, value: Ptr);
}
#[link(name = "glib-2.0")]
unsafe extern "C" {
    pub fn g_variant_get_child_value(value: Ptr, index: usize) -> Ptr;
    pub fn g_variant_get_string(value: Ptr, length: *mut usize) -> *const c_char;
    pub fn g_variant_get_uint32(value: Ptr) -> c_uint;
    pub fn g_variant_new_uint32(value: c_uint) -> Ptr;
    pub fn g_variant_new_tuple(children: *const Ptr, count: usize) -> Ptr;
    pub fn g_variant_unref(value: Ptr);
    #[cfg(test)]
    pub fn g_free(value: Ptr);
}

#[link(name = "pango-1.0")]
unsafe extern "C" {
    pub fn pango_attr_list_new() -> Ptr;
    pub fn pango_attr_list_copy(list: Ptr) -> Ptr;
    pub fn pango_attr_list_change(list: Ptr, attribute: Ptr);
    pub fn pango_attr_list_unref(list: Ptr);
    pub fn pango_attr_line_height_new_absolute(height: c_int) -> Ptr;
}
