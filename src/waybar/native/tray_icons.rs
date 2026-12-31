//! Normalize tray images independently of the SNI activation bridge.
use super::{CStr, Ptr, c_char, c_int, c_uint, g_object_unref, null_mut};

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
