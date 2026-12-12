// GTK 3 file chooser module. Keep the chooser's own rows, activation and drag targets.
#include <gtk/gtk.h>

static GtkWidget *descendant(GtkWidget *widget, GType type, const char *style) {
    if (g_type_is_a(G_OBJECT_TYPE(widget), type) &&
        (!style || gtk_style_context_has_class(gtk_widget_get_style_context(widget), style)))
        return widget;
    if (!GTK_IS_CONTAINER(widget))
        return NULL;
    g_autoptr(GList) children = gtk_container_get_children(GTK_CONTAINER(widget));
    for (GList *it = children; it; it = it->next) {
        GtkWidget *found = descendant(it->data, type, style);
        if (found)
            return found;
    }
    return NULL;
}

enum Section { PLACES, DEVICES, NETWORK };

static enum Section section(GtkListBoxRow *row) {
    g_autofree char *uri = NULL;
    g_autoptr(GVolume) volume = NULL;
    g_autoptr(GMount) mount = NULL;
    g_autoptr(GDrive) drive = NULL;
    g_object_get(row, "uri", &uri, "volume", &volume, "mount", &mount, "drive", &drive, NULL);
    if (!g_strcmp0(uri, "other-locations:///") || !g_strcmp0(uri, "network:///"))
        return NETWORK;
    if (drive || volume || mount || !g_strcmp0(uri, "file:///"))
        return DEVICES;
    return PLACES;
}

// Keep the chooser's shortcuts and bookmark order together above the drives.
static gint compare_rows(GtkListBoxRow *a, GtkListBoxRow *b, gpointer data) {
    int group = (int)section(a) - (int)section(b);
    if (group)
        return group;
    int sa = 0, sb = 0, ia = 0, ib = 0;
    g_object_get(a, "section-type", &sa, "order-index", &ia, NULL);
    g_object_get(b, "section-type", &sb, "order-index", &ib, NULL);
    if (sa != sb)
        return sa - sb;
    return (ia > ib) - (ia < ib);
}

static void style_row(GtkListBoxRow *row, GtkListBoxRow *before, gpointer data) {
    GtkWidget *widget = GTK_WIDGET(row);
    GtkLabel *label = GTK_LABEL(descendant(widget, GTK_TYPE_LABEL, "sidebar-label"));
    GtkImage *image = GTK_IMAGE(descendant(widget, GTK_TYPE_IMAGE, "sidebar-icon"));
    if (!label || !image)
        return;

    enum Section group = section(row);
    if (!before || section(before) != group) {
        static const char *titles[] = {"Places", "Devices", "Network"};
        GtkWidget *header = gtk_label_new(g_dgettext("thunar", titles[group]));
        gtk_label_set_xalign(GTK_LABEL(header), 0);
        gtk_style_context_add_class(gtk_widget_get_style_context(header), "chooser-heading");
        gtk_widget_show(header);
        gtk_list_box_row_set_header(row, header);
    } else {
        gtk_list_box_row_set_header(row, NULL);
    }

    gtk_label_set_line_wrap(label, FALSE);
    gtk_label_set_single_line_mode(label, TRUE);
    gtk_label_set_ellipsize(label, PANGO_ELLIPSIZE_END);
    gtk_label_set_max_width_chars(label, 22);
    gtk_image_set_pixel_size(image, 24);

    g_autofree char *uri = NULL;
    g_object_get(row, "uri", &uri, NULL);
    const char *name = NULL;
    if (!g_strcmp0(uri, "file:///")) {
        gtk_label_set_text(label, g_dgettext("thunar", "File System"));
        name = "drive-harddisk";
    } else if (group == NETWORK) {
        gtk_label_set_text(label, g_dgettext("thunar", "Browse Network"));
        name = "network-workgroup";
    } else {
        GIcon *icon = NULL;
        gtk_image_get_gicon(image, &icon, NULL);
        if (G_IS_THEMED_ICON(icon))
            name = g_themed_icon_get_names(G_THEMED_ICON(icon))[0];
    }
    if (name) {
        g_autofree char *regular = g_strdup(name);
        if (g_str_has_suffix(regular, "-symbolic"))
            regular[strlen(regular) - strlen("-symbolic")] = 0;
        g_autoptr(GIcon) icon = g_themed_icon_new_with_default_fallbacks(
            g_str_equal(regular, "inode-directory") ? "folder" : regular);
        gtk_image_set_from_gicon(image, icon, GTK_ICON_SIZE_LARGE_TOOLBAR);
    }
}

static gboolean realized(GSignalInvocationHint *hint, guint count, const GValue *args, gpointer data) {
    GtkWidget *widget = g_value_get_object(args);
    if (!GTK_IS_PLACES_SIDEBAR(widget) ||
        !gtk_widget_get_ancestor(widget, GTK_TYPE_FILE_CHOOSER_WIDGET) ||
        g_object_get_data(G_OBJECT(widget), "arch-chooser"))
        return TRUE;

    GtkListBox *list = GTK_LIST_BOX(descendant(widget, GTK_TYPE_LIST_BOX, NULL));
    GtkListBoxRow *first = list ? gtk_list_box_get_row_at_index(list, 0) : NULL;
    // GtkSidebarRow is private to GTK 3. Leave other implementations alone.
    if (!first)
        return TRUE;
    const char *properties[] = {"uri", "volume", "mount", "drive", "section-type", "order-index"};
    for (guint i = 0; i < G_N_ELEMENTS(properties); ++i) {
        if (!g_object_class_find_property(G_OBJECT_GET_CLASS(first), properties[i]))
            return TRUE;
    }
    g_object_set_data(G_OBJECT(widget), "arch-chooser", GINT_TO_POINTER(1));
    gtk_list_box_set_sort_func(list, compare_rows, NULL, NULL);
    gtk_list_box_set_header_func(list, style_row, NULL, NULL);
    if (gtk_places_sidebar_get_show_other_locations(GTK_PLACES_SIDEBAR(widget))) {
        g_autoptr(GFile) root = g_file_new_for_path("/");
        gtk_places_sidebar_add_shortcut(GTK_PLACES_SIDEBAR(widget), root);
    }
    return TRUE;
}

G_MODULE_EXPORT void gtk_module_init(gint *argc, gchar ***argv) {
    gpointer klass = g_type_class_ref(GTK_TYPE_WIDGET);
    g_signal_add_emission_hook(g_signal_lookup("realize", GTK_TYPE_WIDGET), 0, realized, NULL, NULL);
    g_type_class_unref(klass);
}
