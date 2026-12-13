//! Route only Waybar's outgoing primary SNI call. The native item has already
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
