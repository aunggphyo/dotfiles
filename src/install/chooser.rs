//! GTK 3 file chooser module. GTK owns the rows, activation and drag targets.
#[path = "chooser_dialog.rs"]
mod dialog;
#[path = "../waybar/native/gtk3.rs"]
mod gtk3;
use gtk3::*;
use std::{
    ffi::{CStr, CString, c_char, c_float, c_int, c_uint},
    ptr::null_mut,
};

const WATCHED: &CStr = c"arch-chooser";
const GTK_ICON_SIZE_LARGE_TOOLBAR: c_int = 3;
const PANGO_ELLIPSIZE_END: c_int = 3;

#[link(name = "gtk-3")]
unsafe extern "C" {
    fn gtk_places_sidebar_get_type() -> usize;
    fn gtk_file_chooser_widget_get_type() -> usize;
    fn gtk_list_box_get_type() -> usize;
    fn gtk_image_get_type() -> usize;
    fn gtk_widget_get_ancestor(widget: Ptr, kind: usize) -> Ptr;
    fn gtk_style_context_has_class(context: Ptr, name: *const c_char) -> c_int;
    fn gtk_list_box_get_row_at_index(list: Ptr, index: c_int) -> Ptr;
    fn gtk_list_box_set_sort_func(
        list: Ptr,
        compare: unsafe extern "C" fn(Ptr, Ptr, Ptr) -> c_int,
        data: Ptr,
        destroy: Option<Callback>,
    );
    fn gtk_list_box_set_header_func(
        list: Ptr,
        update: unsafe extern "C" fn(Ptr, Ptr, Ptr),
        data: Ptr,
        destroy: Option<Callback>,
    );
    fn gtk_list_box_row_set_header(row: Ptr, header: Ptr);
    fn gtk_places_sidebar_get_show_other_locations(sidebar: Ptr) -> c_int;
    fn gtk_places_sidebar_add_shortcut(sidebar: Ptr, file: Ptr);
    fn gtk_label_new(text: *const c_char) -> Ptr;
    fn gtk_label_set_xalign(label: Ptr, align: c_float);
    fn gtk_label_set_line_wrap(label: Ptr, wrap: c_int);
    fn gtk_label_set_single_line_mode(label: Ptr, single: c_int);
    fn gtk_label_set_ellipsize(label: Ptr, mode: c_int);
    fn gtk_label_set_max_width_chars(label: Ptr, width: c_int);
    fn gtk_label_set_text(label: Ptr, text: *const c_char);
    fn gtk_image_set_pixel_size(image: Ptr, size: c_int);
    fn gtk_image_get_gicon(image: Ptr, icon: *mut Ptr, size: *mut c_int);
    fn gtk_image_set_from_gicon(image: Ptr, icon: Ptr, size: c_int);
}

#[link(name = "gobject-2.0")]
unsafe extern "C" {
    fn g_object_get(object: Ptr, property: *const c_char, ...);
    fn g_object_class_find_property(class: Ptr, property: *const c_char) -> Ptr;
    fn g_type_from_name(name: *const c_char) -> usize;
    fn g_type_class_peek(kind: usize) -> Ptr;
    fn g_type_class_unref(class: Ptr);
}

#[link(name = "gio-2.0")]
unsafe extern "C" {
    fn g_file_new_for_path(path: *const c_char) -> Ptr;
    fn g_themed_icon_get_type() -> usize;
    fn g_themed_icon_get_names(icon: Ptr) -> *const *const c_char;
    fn g_themed_icon_new_with_default_fallbacks(name: *const c_char) -> Ptr;
}

#[link(name = "glib-2.0")]
unsafe extern "C" {
    fn g_free(value: Ptr);
    fn g_dgettext(domain: *const c_char, text: *const c_char) -> *const c_char;
}

struct WidgetSearch {
    kind: usize,
    class: Option<&'static CStr>,
    found: Ptr,
}

unsafe extern "C" fn find_widget(widget: Ptr, data: Ptr) {
    // SAFETY: GtkContainer calls foreach synchronously with live children and
    // the same stack-owned search. No Rust borrow crosses a recursive call.
    unsafe {
        let search = data.cast::<WidgetSearch>();
        if !(*search).found.is_null() {
            return;
        }
        if g_type_check_instance_is_a(widget, (*search).kind) != 0
            && (*search).class.is_none_or(|class| {
                gtk_style_context_has_class(gtk_widget_get_style_context(widget), class.as_ptr())
                    != 0
            })
        {
            (*search).found = widget;
        } else if g_type_check_instance_is_a(widget, gtk_container_get_type()) != 0 {
            gtk_container_foreach(widget, find_widget, data);
        }
    }
}

unsafe fn descendant(widget: Ptr, kind: usize, class: Option<&'static CStr>) -> Ptr {
    let mut search = WidgetSearch {
        kind,
        class,
        found: null_mut(),
    };
    unsafe { find_widget(widget, (&raw mut search).cast()) };
    search.found
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Section {
    Places,
    Devices,
    Network,
}

struct Row {
    section: Section,
    filesystem: bool,
}

impl Row {
    unsafe fn read(row: Ptr) -> Self {
        let mut uri: *mut c_char = null_mut();
        let (mut volume, mut mount, mut drive): (Ptr, Ptr, Ptr) =
            (null_mut(), null_mut(), null_mut());
        // SAFETY: the properties were checked at registration. GTK returns
        // an owned string and a reference for each non-null GObject.
        unsafe {
            g_object_get(
                row,
                c"uri".as_ptr(),
                &raw mut uri,
                c"volume".as_ptr(),
                &raw mut volume,
                c"mount".as_ptr(),
                &raw mut mount,
                c"drive".as_ptr(),
                &raw mut drive,
                null_mut::<c_char>(),
            );
            let uri_bytes = if uri.is_null() {
                b""
            } else {
                CStr::from_ptr(uri).to_bytes()
            };
            let filesystem = uri_bytes == b"file:///";
            let section = match uri_bytes {
                b"other-locations:///" | b"network:///" => Section::Network,
                _ if filesystem || !volume.is_null() || !mount.is_null() || !drive.is_null() => {
                    Section::Devices
                }
                _ => Section::Places,
            };
            for object in [volume, mount, drive] {
                if !object.is_null() {
                    g_object_unref(object);
                }
            }
            g_free(uri.cast());
            Self {
                section,
                filesystem,
            }
        }
    }
}

unsafe fn gtk_order(row: Ptr) -> (c_int, c_int) {
    let (mut section, mut index) = (0, 0);
    unsafe {
        g_object_get(
            row,
            c"section-type".as_ptr(),
            &raw mut section,
            c"order-index".as_ptr(),
            &raw mut index,
            null_mut::<c_char>(),
        );
    }
    (section, index)
}

unsafe extern "C" fn compare_rows(a: Ptr, b: Ptr, _: Ptr) -> c_int {
    unsafe {
        // Preserve GTK's order within each group, including bookmark order.
        Row::read(a)
            .section
            .cmp(&Row::read(b).section)
            .then_with(|| gtk_order(a).cmp(&gtk_order(b))) as c_int
    }
}

unsafe fn translated(text: &CStr) -> *const c_char {
    unsafe { g_dgettext(c"thunar".as_ptr(), text.as_ptr()) }
}

unsafe fn regular_icon(image: Ptr) -> Option<CString> {
    unsafe {
        let mut icon = null_mut();
        gtk_image_get_gicon(image, &raw mut icon, null_mut());
        if icon.is_null() || g_type_check_instance_is_a(icon, g_themed_icon_get_type()) == 0 {
            return None;
        }
        let names = g_themed_icon_get_names(icon);
        if names.is_null() || (*names).is_null() {
            return None;
        }
        let name = CStr::from_ptr(*names).to_bytes();
        let regular = name.strip_suffix(b"-symbolic").unwrap_or(name);
        if regular == b"inode-directory" {
            Some(c"folder".to_owned())
        } else {
            CString::new(regular).ok()
        }
    }
}

unsafe extern "C" fn style_row(row: Ptr, before: Ptr, _: Ptr) {
    // SAFETY: GTK passes live rows. Widgets returned by descendant are borrowed.
    unsafe {
        let label = descendant(row, gtk_label_get_type(), Some(c"sidebar-label"));
        let image = descendant(row, gtk_image_get_type(), Some(c"sidebar-icon"));
        if label.is_null() || image.is_null() {
            return;
        }

        let row_info = Row::read(row);
        let header = if before.is_null() || Row::read(before).section != row_info.section {
            let title = match row_info.section {
                Section::Places => c"Places",
                Section::Devices => c"Devices",
                Section::Network => c"Network",
            };
            let header = gtk_label_new(translated(title));
            gtk_label_set_xalign(header, 0.0);
            gtk_style_context_add_class(
                gtk_widget_get_style_context(header),
                c"chooser-heading".as_ptr(),
            );
            gtk_widget_set_visible(header, 1);
            header
        } else {
            null_mut()
        };
        gtk_list_box_row_set_header(row, header);

        gtk_label_set_line_wrap(label, 0);
        gtk_label_set_single_line_mode(label, 1);
        gtk_label_set_ellipsize(label, PANGO_ELLIPSIZE_END);
        gtk_label_set_max_width_chars(label, 22);
        gtk_image_set_pixel_size(image, 24);

        let name = if row_info.filesystem {
            gtk_label_set_text(label, translated(c"File System"));
            Some(c"drive-harddisk".to_owned())
        } else if row_info.section == Section::Network {
            gtk_label_set_text(label, translated(c"Browse Network"));
            Some(c"network-workgroup".to_owned())
        } else {
            regular_icon(image)
        };
        if let Some(name) = name {
            let icon = g_themed_icon_new_with_default_fallbacks(name.as_ptr());
            gtk_image_set_from_gicon(image, icon, GTK_ICON_SIZE_LARGE_TOOLBAR);
            g_object_unref(icon);
        }
    }
}

unsafe extern "C" fn realized(_: Ptr, _: c_uint, args: Ptr, _: Ptr) -> c_int {
    // SAFETY: the realize hook receives the emitting GtkWidget in its first GValue.
    unsafe {
        let widget = g_value_get_object(args);
        if dialog::is_dialog(widget) {
            dialog::style_actions(widget);
            return 1;
        }
        if g_type_check_instance_is_a(widget, gtk_places_sidebar_get_type()) == 0
            || gtk_widget_get_ancestor(widget, gtk_file_chooser_widget_get_type()).is_null()
            || !g_object_get_data(widget, WATCHED.as_ptr()).is_null()
        {
            return 1;
        }

        let list = descendant(widget, gtk_list_box_get_type(), None);
        if list.is_null() {
            return 1;
        }
        let first = gtk_list_box_get_row_at_index(list, 0);
        // GtkSidebarRow is private to GTK 3. Check its properties before use.
        let kind = g_type_from_name(c"GtkSidebarRow".as_ptr());
        if first.is_null() || kind == 0 || g_type_check_instance_is_a(first, kind) == 0 {
            return 1;
        }
        let class = g_type_class_peek(kind);
        for property in [
            c"uri",
            c"volume",
            c"mount",
            c"drive",
            c"section-type",
            c"order-index",
        ] {
            if g_object_class_find_property(class, property.as_ptr()).is_null() {
                return 1;
            }
        }
        g_object_set_data(widget, WATCHED.as_ptr(), widget);
        gtk_list_box_set_sort_func(list, compare_rows, null_mut(), None);
        gtk_list_box_set_header_func(list, style_row, null_mut(), None);
        if gtk_places_sidebar_get_show_other_locations(widget) != 0 {
            let root = g_file_new_for_path(c"/".as_ptr());
            gtk_places_sidebar_add_shortcut(widget, root);
            g_object_unref(root);
        }
        1
    }
}

/// # Safety
/// Called by GTK 3 during initialization on its main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gtk_module_init(_: Ptr, _: Ptr) {
    unsafe {
        dialog::install();
        let kind = gtk_widget_get_type();
        let class = g_type_class_ref(kind);
        g_signal_add_emission_hook(
            g_signal_lookup(c"realize".as_ptr(), kind),
            0,
            realized,
            null_mut(),
            None,
        );
        g_type_class_unref(class);
    }
}
