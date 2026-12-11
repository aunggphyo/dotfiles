//! GTK's native ext-session-lock API, provided by the existing layer-shell library.
use gtk4::{
    gdk,
    glib::{self, translate::*},
    prelude::*,
};
use std::ffi::c_void;
#[link(name = "gtk4-layer-shell")]
unsafe extern "C" {
    fn gtk_session_lock_is_supported() -> i32;
    fn gtk_session_lock_instance_new() -> *mut glib::gobject_ffi::GObject;
    fn gtk_session_lock_instance_lock(instance: *mut c_void) -> i32;
    fn gtk_session_lock_instance_unlock(instance: *mut c_void);
    fn gtk_session_lock_instance_assign_window_to_monitor(
        instance: *mut c_void,
        window: *mut gtk4::ffi::GtkWindow,
        monitor: *mut gdk::ffi::GdkMonitor,
    );
}
#[derive(Clone)]
pub(super) struct Session(pub glib::Object);
impl Session {
    pub fn new() -> Option<Self> {
        // SAFETY: called on GTK's main thread; the constructor transfers ownership.
        unsafe {
            if gtk_session_lock_is_supported() == 0 {
                return None;
            }
            Some(Self(from_glib_full(gtk_session_lock_instance_new())))
        }
    }
    pub fn lock(&self) -> bool {
        unsafe { gtk_session_lock_instance_lock(self.0.as_ptr().cast()) != 0 }
    }
    pub fn unlock(&self) {
        unsafe { gtk_session_lock_instance_unlock(self.0.as_ptr().cast()) }
    }
    pub fn assign(&self, window: &gtk4::Window, monitor: &gdk::Monitor) {
        unsafe {
            gtk_session_lock_instance_assign_window_to_monitor(
                self.0.as_ptr().cast(),
                window.to_glib_none().0,
                monitor.to_glib_none().0,
            )
        }
    }
    pub fn monitor(&self, callback: impl Fn(gdk::Monitor) + 'static) {
        self.0.connect_local("monitor", false, move |args| {
            callback(args[1].get().expect("native monitor signal"));
            None
        });
    }
    pub fn signal(&self, name: &str, callback: impl Fn() + 'static) {
        self.0.connect_local(name, false, move |_| {
            callback();
            None
        });
    }
}
