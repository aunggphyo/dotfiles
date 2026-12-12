//! Standalone GTK 3 renderer for the power menu.
use std::{
    ffi::{CString, c_char, c_void},
    ptr::null_mut,
};
type Ptr = *mut c_void;
#[link(name = "gtk-3")]
#[link(name = "gdk-3")]
#[link(name = "gdk_pixbuf-2.0")]
unsafe extern "C" {
    fn gtk_init_check(argc: Ptr, argv: Ptr) -> i32;
    fn gtk_offscreen_window_new() -> Ptr;
    fn gtk_box_new(axis: i32, spacing: i32) -> Ptr;
    fn gtk_container_add(parent: Ptr, child: Ptr);
    fn gtk_button_new_with_label(label: *const c_char) -> Ptr;
    fn gtk_widget_set_name(widget: Ptr, name: *const c_char);
    fn gtk_widget_set_size_request(widget: Ptr, width: i32, height: i32);
    fn gtk_css_provider_new() -> Ptr;
    fn gtk_css_provider_load_from_path(provider: Ptr, path: *const c_char, error: Ptr) -> i32;
    fn gtk_style_context_add_provider_for_screen(screen: Ptr, provider: Ptr, priority: u32);
    fn gdk_screen_get_default() -> Ptr;
    fn gtk_widget_show_all(widget: Ptr);
    fn gtk_events_pending() -> i32;
    fn gtk_main_iteration() -> i32;
    fn gtk_offscreen_window_get_pixbuf(window: Ptr) -> Ptr;
    fn gtk_widget_destroy(widget: Ptr);
    fn gdk_pixbuf_savev(
        pixbuf: Ptr,
        path: *const c_char,
        format: *const c_char,
        keys: Ptr,
        values: Ptr,
        error: Ptr,
    ) -> i32;
}
fn main() {
    // SAFETY: GTK runs on the main thread. The window owns its children until destruction.
    unsafe {
        let null = null_mut();
        assert_ne!(gtk_init_check(null, null), 0);
        let provider = gtk_css_provider_new();
        assert_ne!(
            gtk_css_provider_load_from_path(provider, c"wlogout/style.css".as_ptr(), null),
            0
        );
        gtk_style_context_add_provider_for_screen(gdk_screen_get_default(), provider, 800);
        let window = gtk_offscreen_window_new();
        let row = gtk_box_new(0, 0);
        gtk_container_add(window, row);
        for label in [
            "Lock",
            "Shutdown",
            "Suspend",
            "Reboot",
            "Logout",
            "Hibernate",
        ] {
            let button = gtk_button_new_with_label(CString::new(label).unwrap().as_ptr());
            gtk_widget_set_name(button, CString::new(label.to_lowercase()).unwrap().as_ptr());
            gtk_widget_set_size_request(button, 160, 300);
            gtk_container_add(row, button);
        }
        gtk_widget_show_all(window);
        while gtk_events_pending() != 0 {
            gtk_main_iteration();
        }
        let image = gtk_offscreen_window_get_pixbuf(window);
        assert!(!image.is_null());
        assert_ne!(
            gdk_pixbuf_savev(
                image,
                c"menu.png".as_ptr(),
                c"png".as_ptr(),
                null,
                null,
                null
            ),
            0
        );
        gtk_widget_destroy(window);
    }
}
