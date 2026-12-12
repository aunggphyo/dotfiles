//! Arrange GTK 3's own chooser widgets before the dialog is realized.
use super::*;
use std::{ptr::NonNull, sync::OnceLock};

const HORIZONTAL: c_int = 0;
const CENTER: c_int = 3;
const END: c_int = 2;
const BUTTONBOX_EXPAND: c_int = 5;
const OPEN: c_int = 0;
const SELECT_FOLDER: c_int = 2;
const CANCEL: c_int = -6;
const ACCEPT_RESPONSES: [c_int; 4] = [-3, -5, -8, -10];
const SYNC_CREATE: c_uint = 2;

type Constructor = unsafe extern "C" fn(usize, c_uint, *mut ConstructParam) -> Ptr;
type Constructed = unsafe extern "C" fn(Ptr);

// Public prefixes from GLib's gobject.h. No GTK private structs are accessed.
#[repr(C)]
struct ObjectClass {
    kind: usize,
    construct_properties: Ptr,
    constructor: Constructor,
    set_property: Ptr,
    get_property: Ptr,
    dispose: Ptr,
    finalize: Ptr,
    dispatch_properties_changed: Ptr,
    notify: Ptr,
    constructed: Constructed,
}

#[repr(C)]
struct ConstructParam {
    spec: Ptr,
    value: *mut Value,
}

#[repr(C)]
union ValueData {
    integer: u64,
    float: f64,
    pointer: Ptr,
}

#[repr(C)]
struct Value {
    kind: usize,
    data: [ValueData; 2],
}

static ORIGINAL: OnceLock<(Constructor, Constructed)> = OnceLock::new();

#[link(name = "gobject-2.0")]
unsafe extern "C" {
    fn g_object_set(object: Ptr, property: *const c_char, ...);
    fn g_object_bind_property(
        source: Ptr,
        source_property: *const c_char,
        target: Ptr,
        target_property: *const c_char,
        flags: c_uint,
    ) -> Ptr;
    fn g_param_spec_get_name(spec: Ptr) -> *const c_char;
    fn g_value_init(value: *mut Value, kind: usize) -> *mut Value;
    fn g_value_set_int(value: *mut Value, value_int: c_int);
    fn g_value_unset(value: *mut Value);
}

#[link(name = "gtk-3")]
unsafe extern "C" {
    fn gtk_file_chooser_dialog_get_type() -> usize;
    fn gtk_search_entry_get_type() -> usize;
    fn gtk_stack_get_type() -> usize;
    fn gtk_spinner_get_type() -> usize;
    fn gtk_tree_view_get_type() -> usize;
    fn gtk_file_chooser_get_action(chooser: Ptr) -> c_int;
    fn gtk_dialog_get_action_area(dialog: Ptr) -> Ptr;
    fn gtk_dialog_get_content_area(dialog: Ptr) -> Ptr;
    fn gtk_dialog_get_header_bar(dialog: Ptr) -> Ptr;
    fn gtk_dialog_get_widget_for_response(dialog: Ptr, response: c_int) -> Ptr;
    fn gtk_window_set_titlebar(window: Ptr, bar: Ptr);
    fn gtk_header_bar_new() -> Ptr;
    fn gtk_header_bar_set_custom_title(bar: Ptr, widget: Ptr);
    fn gtk_header_bar_set_has_subtitle(bar: Ptr, has_subtitle: c_int);
    fn gtk_box_new(orientation: c_int, spacing: c_int) -> Ptr;
    fn gtk_box_pack_start(container: Ptr, child: Ptr, expand: c_int, fill: c_int, padding: c_uint);
    fn gtk_box_pack_end(container: Ptr, child: Ptr, expand: c_int, fill: c_int, padding: c_uint);
    fn gtk_box_reorder_child(container: Ptr, child: Ptr, position: c_int);
    fn gtk_box_set_spacing(container: Ptr, spacing: c_int);
    fn gtk_button_box_set_layout(container: Ptr, layout: c_int);
    fn gtk_button_box_set_child_non_homogeneous(container: Ptr, child: Ptr, non_homogeneous: c_int);
    fn gtk_button_set_label(button: Ptr, label: *const c_char);
    fn gtk_button_get_label(button: Ptr) -> *const c_char;
    fn gtk_button_set_use_underline(button: Ptr, underline: c_int);
    fn gtk_button_get_type() -> usize;
    fn gtk_container_set_border_width(container: Ptr, border_width: c_uint);
    fn gtk_container_remove(container: Ptr, child: Ptr);
    fn gtk_separator_new(orientation: c_int) -> Ptr;
    fn gtk_widget_set_hexpand(widget: Ptr, expand: c_int);
    fn gtk_widget_set_halign(widget: Ptr, align: c_int);
    fn gtk_widget_set_valign(widget: Ptr, align: c_int);
    fn gtk_widget_set_size_request(widget: Ptr, width: c_int, height: c_int);
    fn gtk_widget_get_template_child(widget: Ptr, kind: usize, name: *const c_char) -> Ptr;
    fn gtk_entry_set_width_chars(entry: Ptr, width: c_int);
    fn gtk_entry_set_placeholder_text(entry: Ptr, text: *const c_char);
    fn gtk_entry_get_text(entry: Ptr) -> *const c_char;
    fn gtk_stack_get_visible_child_name(stack: Ptr) -> *const c_char;
    fn gtk_stack_set_visible_child_name(stack: Ptr, name: *const c_char);
    fn gtk_stack_get_child_by_name(stack: Ptr, name: *const c_char) -> Ptr;
}

pub(super) unsafe fn install() {
    unsafe {
        let class = g_type_class_ref(gtk_file_chooser_dialog_get_type()).cast::<ObjectClass>();
        if ORIGINAL
            .set(((*class).constructor, (*class).constructed))
            .is_ok()
        {
            (*class).constructor = construct;
            (*class).constructed = constructed;
        }
        // Keep the class referenced because the module supplies its callbacks.
    }
}

unsafe extern "C" fn construct(kind: usize, count: c_uint, params: *mut ConstructParam) -> Ptr {
    unsafe {
        let Some(&(original, _)) = ORIGINAL.get() else {
            return null_mut();
        };
        if kind != gtk_file_chooser_dialog_get_type() || count == 0 {
            return original(kind, count, params);
        }
        // GtkDialog discovers responses in its original action container.
        // Choose the native footer once, through the construct-only property.
        let params_slice = std::slice::from_raw_parts_mut(params, count as usize);
        let Some(param) = params_slice
            .iter_mut()
            .find(|item| CStr::from_ptr(g_param_spec_get_name(item.spec)) == c"use-header-bar")
        else {
            return original(kind, count, params);
        };
        let mut footer = std::mem::MaybeUninit::<Value>::zeroed();
        let saved = param.value;
        g_value_init(footer.as_mut_ptr(), (*saved).kind);
        g_value_set_int(footer.as_mut_ptr(), 0);
        param.value = footer.as_mut_ptr();
        let dialog = original(kind, count, params);
        param.value = saved;
        g_value_unset(footer.as_mut_ptr());
        dialog
    }
}

unsafe fn add_class(widget: Ptr, name: &CStr) {
    unsafe { gtk_style_context_add_class(gtk_widget_get_style_context(widget), name.as_ptr()) }
}

unsafe fn template_child(widget: Ptr, template: usize, id: &CStr, kind: usize) -> Option<Ptr> {
    unsafe {
        let child = gtk_widget_get_template_child(widget, template, id.as_ptr());
        (!child.is_null() && g_type_check_instance_is_a(child, kind) != 0).then_some(child)
    }
}

unsafe fn connect(source: Ptr, signal: &CStr, handler: *const (), target: Ptr) {
    // The caller supplies the callback for this signal's documented signature.
    unsafe {
        let handler: Callback = std::mem::transmute(handler);
        g_signal_connect_object(source, signal.as_ptr(), Some(handler), target, 0);
    }
}

unsafe extern "C" fn keep_path_bar(stack: Ptr, _: Ptr, _: Ptr) {
    unsafe {
        let visible = gtk_stack_get_visible_child_name(stack);
        if !visible.is_null() && CStr::from_ptr(visible) == c"search" {
            gtk_stack_set_visible_child_name(stack, c"pathbar".as_ptr());
        }
    }
}

unsafe extern "C" fn start_search(entry: Ptr, chooser: Ptr) {
    unsafe {
        if !CStr::from_ptr(gtk_entry_get_text(entry))
            .to_bytes()
            .is_empty()
        {
            let mut searching: c_int = 0;
            g_object_get(
                chooser,
                c"search-mode".as_ptr(),
                &raw mut searching,
                std::ptr::null::<c_char>(),
            );
            if searching == 0 {
                g_object_set(
                    chooser,
                    c"search-mode".as_ptr(),
                    1 as c_int,
                    std::ptr::null::<c_char>(),
                );
            }
        }
    }
}

unsafe fn move_into(widget: Ptr, destination: Ptr) {
    unsafe {
        let parent = gtk_widget_get_parent(widget);
        g_object_ref(widget);
        gtk_container_remove(parent, widget);
        gtk_box_pack_start(destination, widget, 0, 0, 0);
        g_object_unref(widget);
    }
}

unsafe extern "C" fn constructed(dialog: Ptr) {
    unsafe {
        let Some(&(_, original)) = ORIGINAL.get() else {
            return;
        };
        original(dialog);
        // A subclass with its own header actions should retain its layout.
        if !gtk_dialog_get_header_bar(dialog).is_null() {
            return;
        }
        let dialog_kind = gtk_file_chooser_dialog_get_type();
        let chooser_kind = gtk_file_chooser_widget_get_type();
        let Some(chooser) = template_child(dialog, dialog_kind, c"widget", chooser_kind) else {
            return;
        };
        let Some(entry) = template_child(
            chooser,
            chooser_kind,
            c"search_entry",
            gtk_search_entry_get_type(),
        ) else {
            return;
        };
        let Some(spinner) = template_child(
            chooser,
            chooser_kind,
            c"search_spinner",
            gtk_spinner_get_type(),
        ) else {
            return;
        };
        let search_page = gtk_widget_get_parent(entry);
        if search_page.is_null() || gtk_widget_get_parent(spinner) != search_page {
            return;
        }
        let stack = gtk_widget_get_parent(search_page);
        if stack.is_null()
            || g_type_check_instance_is_a(stack, gtk_stack_get_type()) == 0
            || gtk_stack_get_child_by_name(stack, c"pathbar".as_ptr()).is_null()
        {
            return;
        }

        let header = gtk_header_bar_new();
        let header_row = gtk_box_new(HORIZONTAL, 8);
        let title = gtk_label_new(null_mut());
        let search = gtk_box_new(HORIZONTAL, 4);
        let loading = gtk_box_new(HORIZONTAL, 0);
        add_class(header, c"chooser-header");
        add_class(title, c"title");
        add_class(entry, c"chooser-search");
        gtk_label_set_xalign(title, 0.0);
        gtk_label_set_single_line_mode(title, 1);
        gtk_label_set_ellipsize(title, PANGO_ELLIPSIZE_END);
        gtk_widget_set_valign(title, CENTER);
        gtk_widget_set_hexpand(header_row, 1);
        gtk_widget_set_valign(search, CENTER);
        gtk_widget_set_size_request(loading, 16, -1);
        gtk_entry_set_width_chars(entry, 1);
        gtk_widget_set_size_request(entry, 196, -1);

        gtk_box_pack_start(header_row, title, 1, 1, 0);
        gtk_box_pack_end(header_row, search, 0, 0, 0);
        gtk_box_pack_start(search, loading, 0, 0, 0);
        move_into(spinner, loading);
        move_into(entry, search);
        // Find-in-folder and Ctrl+F still use the chooser's original entry,
        // signals and search engine. Its old stack page has no controls now.
        connect(
            stack,
            c"notify::visible-child",
            keep_path_bar as *const (),
            chooser,
        );
        connect(entry, c"changed", start_search as *const (), chooser);

        gtk_header_bar_set_has_subtitle(header, 0);
        gtk_header_bar_set_custom_title(header, header_row);
        gtk_window_set_titlebar(dialog, header);
        g_object_bind_property(
            dialog,
            c"title".as_ptr(),
            title,
            c"label".as_ptr(),
            SYNC_CREATE,
        );
        for widget in [header, header_row, title, search, loading, entry] {
            gtk_widget_set_visible(widget, 1);
        }

        let content = gtk_dialog_get_content_area(dialog);
        let buttons = gtk_dialog_get_action_area(dialog);
        let separator = gtk_separator_new(HORIZONTAL);
        add_class(dialog, c"arch-chooser-dialog");
        add_class(gtk_widget_get_parent(buttons), c"chooser-footer");
        add_class(buttons, c"chooser-actions");
        gtk_box_set_spacing(buttons, 6);
        gtk_container_set_border_width(buttons, 0);
        // EXPAND uses GtkBox's natural sizing, bypassing GtkButtonBox's
        // legacy minimum widths. END alignment gives it only that width.
        gtk_button_box_set_layout(buttons, BUTTONBOX_EXPAND);
        gtk_widget_set_halign(buttons, END);
        gtk_style_context_remove_class(gtk_widget_get_style_context(buttons), c"linked".as_ptr());
        gtk_box_pack_end(content, separator, 0, 1, 0);
        gtk_widget_set_visible(separator, 1);
        if let Some(tree) = template_child(
            chooser,
            chooser_kind,
            c"browse_files_tree_view",
            gtk_tree_view_get_type(),
        ) {
            add_class(tree, c"chooser-files");
        }
        g_object_set_data(dialog, c"arch-chooser-layout".as_ptr(), entry);
    }
}

pub(super) unsafe fn style_actions(dialog: Ptr) {
    unsafe {
        let Some(entry) = NonNull::new(g_object_get_data(dialog, c"arch-chooser-layout".as_ptr()))
        else {
            return;
        };
        let action = gtk_file_chooser_get_action(dialog);
        let placeholder = if action == SELECT_FOLDER {
            c"Search folders…"
        } else {
            c"Search files…"
        };
        gtk_entry_set_placeholder_text(entry.as_ptr(), placeholder.as_ptr());

        let buttons = gtk_dialog_get_action_area(dialog);
        let cancel = gtk_dialog_get_widget_for_response(dialog, CANCEL);
        if !cancel.is_null() && g_type_check_instance_is_a(cancel, gtk_button_get_type()) != 0 {
            gtk_button_set_use_underline(cancel, 1);
            gtk_button_set_label(cancel, translated(c"_Cancel"));
            gtk_box_reorder_child(buttons, cancel, 0);
            gtk_button_box_set_child_non_homogeneous(buttons, cancel, 1);
        }
        for response in ACCEPT_RESPONSES {
            let button = gtk_dialog_get_widget_for_response(dialog, response);
            if button.is_null() || g_type_check_instance_is_a(button, gtk_button_get_type()) == 0 {
                continue;
            }
            add_class(button, c"suggested-action");
            gtk_button_box_set_child_non_homogeneous(buttons, button, 1);
            let label = gtk_button_get_label(button);
            let is_save = !label.is_null()
                && [
                    c"Save".as_ptr(),
                    c"_Save".as_ptr(),
                    g_dgettext(c"xdg-desktop-portal-gtk".as_ptr(), c"_Save".as_ptr()),
                ]
                .into_iter()
                .any(|save| CStr::from_ptr(label) == CStr::from_ptr(save));
            // The portal's SaveFiles action uses a folder chooser with a Save button.
            if (action == OPEN || action == SELECT_FOLDER) && !is_save {
                gtk_button_set_use_underline(button, 1);
                gtk_button_set_label(button, translated(c"_Select"));
            }
        }
    }
}

pub(super) unsafe fn is_dialog(widget: Ptr) -> bool {
    unsafe { g_type_check_instance_is_a(widget, gtk_file_chooser_dialog_get_type()) != 0 }
}
