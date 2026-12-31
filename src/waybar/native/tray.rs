//! Fit Waybar tray images and route primary SNI activation. The native item has already
//! resolved its service, path and click coordinates, including inside drawers.
use super::{CStr, Ptr, c_char, c_int, c_uint, g_object_unref, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};

const NAME: &CStr = c"org.arch.Waybar.Tray";
static READY: AtomicBool = AtomicBool::new(false);

unsafe extern "C" {
    fn g_bus_watch_name_on_connection(
        bus: Ptr,
        name: *const c_char,
        flags: c_uint,
        appeared: unsafe extern "C" fn(Ptr, *const c_char, *const c_char, Ptr),
        vanished: unsafe extern "C" fn(Ptr, *const c_char, Ptr),
        data: Ptr,
        destroy: Ptr,
    ) -> c_uint;
    fn g_dbus_connection_add_filter(
        bus: Ptr,
        filter: unsafe extern "C" fn(Ptr, Ptr, c_int, Ptr) -> Ptr,
        data: Ptr,
        destroy: Ptr,
    ) -> c_uint;
    fn g_dbus_message_get_message_type(msg: Ptr) -> c_int;
    fn g_dbus_message_get_member(msg: Ptr) -> *const c_char;
    fn g_dbus_message_get_interface(msg: Ptr) -> *const c_char;
    fn g_dbus_message_get_destination(msg: Ptr) -> *const c_char;
    fn g_dbus_message_get_path(msg: Ptr) -> *const c_char;
    fn g_dbus_message_get_signature(msg: Ptr) -> *const c_char;
    fn g_dbus_message_get_body(msg: Ptr) -> Ptr;
    fn g_dbus_message_get_serial(msg: Ptr) -> c_uint;
    fn g_dbus_message_set_serial(msg: Ptr, serial: c_uint);
    fn g_dbus_message_get_flags(msg: Ptr) -> c_uint;
    fn g_dbus_message_set_flags(msg: Ptr, flags: c_uint);
    fn g_dbus_message_new_method_call(
        dest: *const c_char,
        path: *const c_char,
        iface: *const c_char,
        method: *const c_char,
    ) -> Ptr;
    fn g_dbus_message_set_body(msg: Ptr, body: Ptr);
    fn g_variant_new(format: *const c_char, ...) -> Ptr;
}

pub(super) fn ready() -> bool {
    READY.load(Ordering::Relaxed)
}
unsafe extern "C" fn appeared(_: Ptr, _: *const c_char, _: *const c_char, _: Ptr) {
    READY.store(true, Ordering::Relaxed);
}
unsafe extern "C" fn vanished(_: Ptr, _: *const c_char, _: Ptr) {
    READY.store(false, Ordering::Relaxed);
}
pub unsafe fn install(bus: Ptr) {
    // SAFETY: the module and shared session connection live for Waybar's lifetime.
    unsafe {
        g_bus_watch_name_on_connection(
            bus,
            NAME.as_ptr(),
            0,
            appeared,
            vanished,
            null_mut(),
            null_mut(),
        );
        g_dbus_connection_add_filter(bus, filter, null_mut(), null_mut());
    }
}

unsafe extern "C" fn filter(_: Ptr, msg: Ptr, incoming: c_int, _: Ptr) -> Ptr {
    if incoming != 0 || !ready() {
        return msg;
    }
    // SAFETY: GIO transfers the message to the filter. Borrowed headers and
    // body remain valid until the replacement has copied/referenced them.
    unsafe {
        if g_dbus_message_get_message_type(msg) != 1 {
            return msg;
        }
        let member = g_dbus_message_get_member(msg);
        if member.is_null() || CStr::from_ptr(member) != c"Activate" {
            return msg;
        }
        let iface = g_dbus_message_get_interface(msg);
        let dest = g_dbus_message_get_destination(msg);
        let path = g_dbus_message_get_path(msg);
        if iface.is_null()
            || dest.is_null()
            || path.is_null()
            || ![
                c"org.kde.StatusNotifierItem",
                c"org.freedesktop.StatusNotifierItem",
            ]
            .contains(&CStr::from_ptr(iface))
            || CStr::from_ptr(g_dbus_message_get_signature(msg)) != c"ii"
        {
            return msg;
        }
        let call = g_dbus_message_new_method_call(
            NAME.as_ptr(),
            c"/org/arch/Waybar/Tray".as_ptr(),
            NAME.as_ptr(),
            member,
        );
        g_dbus_message_set_serial(call, g_dbus_message_get_serial(msg));
        g_dbus_message_set_flags(call, g_dbus_message_get_flags(msg) | 2); // NO_AUTO_START
        g_dbus_message_set_body(
            call,
            g_variant_new(
                c"(sss@(ii))".as_ptr(),
                dest,
                path,
                iface,
                g_dbus_message_get_body(msg),
            ),
        );
        g_object_unref(msg);
        call
    }
}

const ICON: c_int = 18;
const SLOT: c_int = 28;
const CENTER: c_int = 3; // GTK_ALIGN_CENTER
const NORMALIZED: &CStr = c"arch-tray-surface";
const ATTACHED: &CStr = c"arch-tray-attached";

unsafe extern "C" {
    fn gtk_box_get_type() -> usize;
    fn gtk_box_set_child_packing(
        tray: Ptr,
        item: Ptr,
        expand: c_int,
        fill: c_int,
        padding: c_uint,
        pack: c_int,
    );
    fn gtk_image_get_type() -> usize;
    fn gtk_image_set_from_surface(image: Ptr, surface: Ptr);
    fn gtk_widget_set_size_request(widget: Ptr, width: c_int, height: c_int);
    fn gtk_widget_set_valign(widget: Ptr, align: c_int);
    fn gtk_widget_set_halign(widget: Ptr, align: c_int);
    fn gtk_widget_get_scale_factor(widget: Ptr) -> c_int;
    fn g_object_get(object: Ptr, property: *const c_char, ...);
    fn gdk_pixbuf_get_from_surface(surface: Ptr, x: c_int, y: c_int, w: c_int, h: c_int) -> Ptr;
    fn cairo_image_surface_get_width(surface: Ptr) -> c_int;
    fn cairo_image_surface_get_height(surface: Ptr) -> c_int;
}

// Waybar sets both themed and application-supplied SNI images as Cairo
// surfaces. Handle replacements too, including attention and status changes.
unsafe extern "C" fn normalize(image: Ptr, _: Ptr, _: Ptr) {
    use super::{
        g_object_get_data, g_object_set_data,
        running_apps::{IconSurface, normalize_icon},
    };
    unsafe {
        let mut source: Ptr = null_mut();
        g_object_get(
            image,
            c"surface".as_ptr(),
            &raw mut source,
            std::ptr::null::<c_char>(),
        );
        if source.is_null() {
            g_object_set_data(image, NORMALIZED.as_ptr(), null_mut());
            return;
        }
        let source = IconSurface(source);
        // Setting the fitted surface emits another notify::surface.
        if source.0 == g_object_get_data(image, NORMALIZED.as_ptr()) {
            return;
        }
        let width = cairo_image_surface_get_width(source.0);
        let height = cairo_image_surface_get_height(source.0);
        if width <= 0 || height <= 0 {
            return;
        }
        let pixels = gdk_pixbuf_get_from_surface(source.0, 0, 0, width, height);
        if pixels.is_null() {
            return;
        }
        let fitted = normalize_icon(pixels, gtk_widget_get_scale_factor(image), ICON);
        g_object_unref(pixels);
        if let Some(surface) = fitted {
            g_object_set_data(image, NORMALIZED.as_ptr(), surface.0);
            gtk_image_set_from_surface(image, surface.0);
        } else {
            // An empty status image must not reserve its source dimensions.
            gtk_image_set_from_surface(image, null_mut());
        }
    }
}

pub(super) unsafe fn attach(image: Ptr) {
    use super::{callback, gtk3::*};
    unsafe {
        if g_type_check_instance_is_a(image, gtk_image_get_type()) == 0
            || !g_object_get_data(image, ATTACHED.as_ptr()).is_null()
        {
            return;
        }
        let item = gtk_widget_get_parent(image);
        if item.is_null() || g_type_check_instance_is_a(item, gtk_event_box_get_type()) == 0 {
            return;
        }
        let tray = gtk_widget_get_parent(item);
        if tray.is_null()
            || g_type_check_instance_is_a(tray, gtk_box_get_type()) == 0
            || CStr::from_ptr(gtk_widget_get_name(tray)) != c"tray"
        {
            return;
        }
        g_object_set_data(image, ATTACHED.as_ptr(), image);
        // Pack from the controls outward so an appended item leaves existing
        // icons anchored against the right edge of this group.
        gtk_box_set_child_packing(tray, item, 0, 0, 0, 1); // GTK_PACK_END
        gtk_widget_set_valign(tray, CENTER);
        gtk_widget_set_size_request(item, SLOT, SLOT);
        gtk_widget_set_valign(item, CENTER);
        gtk_widget_set_halign(image, CENTER);
        gtk_widget_set_valign(image, CENTER);
        g_signal_connect_data(
            image,
            c"notify::surface".as_ptr(),
            callback(normalize as *const ()),
            null_mut(),
            None,
            0,
        );
        normalize(image, null_mut(), null_mut());
    }
}
