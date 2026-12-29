//! GTK4 layer-shell popup stack, shared card widget, and Control Center UI.
use super::lifetime::{Pause, Timer};
use super::model::{
    NotificationParam, NotifyConfig, PositionX, PositionY, RawImageData, SurfaceLayer, css_path,
    recognized_action_icon, safe_pango_markup,
};
use super::motion::{MotionBin, TOKENS, backdrop_input, motion_enabled};
use super::popup::Anchor;
use super::segmented::{SegmentedControl, clear_volume_style, style_volume};
use super::toasts::ToastStack;
use crate::{bus, common::font_weight, devices::brightness};
use gio::glib::{self, ControlFlow, VariantDict};
use gtk4::{
    Align, Application, Box as GtkBox, Button, CssProvider, EventControllerKey, IconTheme, Image,
    Label, ListBox, ListBoxRow, Orientation, Overflow, Picture, ProgressBar, Scale, ScrolledWindow,
    SelectionMode, Separator, Switch, Window, accessible, gdk, pango, prelude::*,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::Path,
    process::Command,
    rc::Rc,
    time::Duration,
};

#[derive(Clone)]
pub enum UiAction {
    Close { id: u32, reason: u32 },
    Invoke { id: u32, action: String },
    Body { id: u32 },
    ToggleDnd(bool),
    ClearAll,
    SetPanelOpen(bool),
}

type ActionCallback = Rc<dyn Fn(UiAction)>;

fn heading_weight(label: &Label) {
    if font_weight::needs_medium(&label.text()) {
        label.add_css_class("medium-fallback");
    } else {
        label.remove_css_class("medium-fallback");
    }
}

fn notification_label(class: &str) -> Label {
    let label = Label::new(None);
    label.add_css_class(class);
    label.set_xalign(0.0);
    // Keep the natural width small. GTK expands the label into the remaining row space.
    label.set_max_width_chars(1);
    label.set_hexpand(true);
    label.set_wrap(false);
    label.set_single_line_mode(true);
    label.set_ellipsize(pango::EllipsizeMode::End);
    label
}

fn single_line(text: &str) -> String {
    text.replace("\r\n", " ").replace(
        [
            '\r', '\n', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}',
        ],
        " ",
    )
}

fn single_line_markup(markup: &str) -> String {
    // Pango decodes numeric character references after processing the markup.
    static BREAK: std::sync::LazyLock<regex_lite::Regex> = std::sync::LazyLock::new(|| {
        regex_lite::Regex::new(r"&#(?:0*(?:10|13|133|8232|8233)|x0*(?:[aAdD]|85|2028|2029));")
            .unwrap()
    });
    single_line(&BREAK.replace_all(markup, "\n"))
}

struct CardHandle {
    row: ListBoxRow,
    notification_box: GtkBox,
    icon_container: gtk4::Overlay,
    img: Image,
    img_app_icon: Image,
    summary: Label,
    body: Label,
    progress_row: GtkBox,
    progress_bar: ProgressBar,
    segmented: SegmentedControl,
    percentage: Label,
    body_image: Picture,
    image_revision: Cell<u64>,
    icon_revision: Cell<u64>,
    divider: Separator,
    footer_scroll: ScrolledWindow,
    actions_box: GtkBox,
    indicator: Cell<Option<(usize, bool)>>,
    current_param: RefCell<NotificationParam>,
}

impl CardHandle {
    fn new(
        param: NotificationParam,
        cfg: &NotifyConfig,
        in_control_center: bool,
        on_action: ActionCallback,
    ) -> Rc<Self> {
        let row = ListBoxRow::new();
        row.set_activatable(false);
        row.set_selectable(false);
        row.set_focusable(false);
        row.add_css_class("notification-row");

        let clamp = GtkBox::new(Orientation::Vertical, 0);
        if !in_control_center {
            clamp.set_width_request(cfg.notification_window_width);
        }
        clamp.add_css_class("notification-background");
        if param.is_hardware_osd() {
            clamp.set_width_request(340);
        }

        let overlay = gtk4::Overlay::new();

        let notification_box = GtkBox::new(Orientation::Vertical, 0);
        notification_box.set_overflow(Overflow::Hidden);
        notification_box.add_css_class("notification");
        if param.is_hardware_osd() {
            notification_box.add_css_class("hardware-osd");
        }
        clamp.append(&notification_box);
        notification_box.append(&overlay);

        let default_action = GtkBox::new(Orientation::Vertical, 0);
        default_action.add_css_class("notification-default-action");
        overlay.set_child(Some(&default_action));

        let content = GtkBox::new(Orientation::Vertical, 4);
        content.add_css_class("notification-content");
        default_action.append(&content);

        let top_row = GtkBox::new(Orientation::Horizontal, 10);
        content.append(&top_row);

        let icon_container = gtk4::Overlay::new();
        icon_container.set_halign(Align::Center);
        icon_container.set_valign(Align::Center);
        icon_container.set_width_request(36);
        icon_container.set_height_request(36);
        icon_container.set_overflow(Overflow::Hidden);
        icon_container.add_css_class("card-icon");
        top_row.append(&icon_container);

        let img = Image::new();
        img.set_halign(Align::Center);
        img.set_valign(Align::Center);
        img.add_css_class("image");
        icon_container.set_child(Some(&img));

        let img_app_icon = Image::new();
        img_app_icon.set_halign(Align::End);
        img_app_icon.set_valign(Align::End);
        img_app_icon.add_css_class("app-icon");
        icon_container.add_overlay(&img_app_icon);

        let text_box = GtkBox::new(Orientation::Vertical, 4);
        text_box.set_hexpand(true);
        text_box.set_valign(Align::Center);
        text_box.add_css_class("text-box");
        top_row.append(&text_box);

        let summary = notification_label("summary");
        summary.connect_label_notify(heading_weight);
        let body = notification_label("body");
        text_box.append(&summary);
        text_box.append(&body);

        let progress_row = GtkBox::new(Orientation::Horizontal, 8);
        text_box.append(&progress_row);

        let progress_bar = ProgressBar::new();
        progress_bar.set_hexpand(true);
        progress_bar.set_valign(Align::Center);
        progress_bar.add_css_class("card-track");
        progress_row.append(&progress_bar);
        let segmented = SegmentedControl::new(false, 0.0, 100.0);
        progress_row.append(&segmented.widget);

        let percentage = Label::new(None);
        percentage.set_xalign(1.0);
        percentage.set_valign(Align::Center);
        percentage.set_width_request(36);
        percentage.add_css_class("card-percent");
        progress_row.append(&percentage);

        let body_image = Picture::new();
        body_image.set_can_shrink(true);
        body_image.set_content_fit(gtk4::ContentFit::Contain);
        body_image.set_halign(Align::Start);
        body_image.add_css_class("body-image");
        body_image.set_visible(false);
        content.append(&body_image);

        let divider = Separator::new(Orientation::Horizontal);
        divider.add_css_class("card-divider");
        notification_box.append(&divider);

        let footer_scroll = ScrolledWindow::new();
        footer_scroll.set_policy(gtk4::PolicyType::Automatic, gtk4::PolicyType::Never);
        footer_scroll.set_propagate_natural_height(true);
        footer_scroll.set_propagate_natural_width(false);
        notification_box.append(&footer_scroll);

        let actions_box = GtkBox::new(Orientation::Horizontal, 14);
        actions_box.add_css_class("notification-alt-actions");
        footer_scroll.set_child(Some(&actions_box));

        let close_button = Button::from_icon_name(crate::icons::symbolic("window-close-symbolic"));
        close_button.set_halign(Align::End);
        close_button.set_valign(Align::Center);
        close_button.set_tooltip_text(Some("Dismiss"));
        close_button.update_property(&[accessible::Property::Label("Dismiss")]);
        close_button.add_css_class("close-button");
        if !param.is_hardware_osd() {
            overlay.add_overlay(&close_button);
        }

        row.set_child(Some(&clamp));

        let card = Rc::new(Self {
            row,
            notification_box,
            icon_container,
            img,
            img_app_icon,
            summary,
            body,
            progress_row,
            progress_bar,
            segmented,
            percentage,
            body_image,
            image_revision: Cell::default(),
            icon_revision: Cell::default(),
            divider,
            footer_scroll,
            actions_box,
            indicator: Cell::default(),
            current_param: RefCell::new(param.clone()),
        });

        let cb_close = on_action.clone();
        let card_for_close = Rc::downgrade(&card);
        close_button.connect_clicked(move |_| {
            if let Some(card) = card_for_close.upgrade() {
                let id = card.current_param.borrow().id;
                cb_close(UiAction::Close {
                    id,
                    reason: super::model::REASON_DISMISSED,
                });
            }
        });

        let click = gtk4::GestureClick::new();
        click.set_button(1);
        click.set_name(Some("notification-body"));
        let cb_default = on_action.clone();
        let card_for_click = Rc::downgrade(&card);
        click.connect_released(move |gesture, presses, _, _| {
            if presses != 1 {
                return;
            }
            if let Some(card) = card_for_click.upgrade() {
                gesture.set_state(gtk4::EventSequenceState::Claimed);
                // The close overlay and footer action buttons are siblings of
                // this body, so their events cannot invoke this gesture.
                cb_default(UiAction::Body {
                    id: card.current_param.borrow().id,
                });
            }
        });
        if !param.is_hardware_osd() {
            default_action.add_controller(click);
        }

        card.update(param, cfg, &on_action);
        card
    }

    // Only history cards need a ListBoxRow. Layer surfaces position the content directly.
    fn take_surface_content(&self) -> gtk4::Widget {
        let child = self.row.child().unwrap();
        self.row.set_child(None::<&gtk4::Widget>);
        child
    }

    fn update(
        self: &Rc<Self>,
        param: NotificationParam,
        cfg: &NotifyConfig,
        on_action: &ActionCallback,
    ) {
        *self.current_param.borrow_mut() = param.clone();

        if param.is_hardware_osd() {
            self.update_osd(&param);
            return;
        }

        for class in ["success", "warning", "error"] {
            self.icon_container.remove_css_class(class);
        }
        if let Some(sem) = param.semantic_class() {
            self.icon_container.add_css_class(sem);
        }

        self.summary.set_text(&single_line(&param.summary));
        self.summary.set_visible(!param.summary.is_empty());

        if let Some(body_text) = param.visible_body() {
            let markup = safe_pango_markup(body_text);
            if param.category == "screenshot.saved" {
                self.body.set_text("Successfully captured");
                self.body.set_tooltip_markup(Some(&markup));
            } else {
                self.body.set_markup(&single_line_markup(&markup));
                self.body.set_tooltip_text(None);
            }
            self.body.set_visible(true);
        } else {
            self.body.set_text("");
            self.body.set_visible(false);
        }

        self.notification_box
            .set_css_classes(&["notification", param.urgency.css_class()]);
        self.segmented.widget.set_visible(false);
        self.progress_bar.set_visible(true);
        if let Some(pct) = param.progress {
            self.progress_bar
                .set_fraction((f64::from(pct) / 100.0).clamp(0.0, 1.0));
            self.percentage.set_text(&format!("{pct}%"));
            self.progress_row.set_visible(true);
        } else {
            self.progress_row.set_visible(false);
        }

        self.update_icons(&param, cfg);
        self.update_inline_image(param.inline_image.as_deref(), cfg);
        self.indicator.set(None);
        self.update_actions(&param, on_action);
    }

    fn update_osd(&self, param: &NotificationParam) {
        self.summary.set_visible(false);
        self.body.set_visible(false);
        self.divider.set_visible(false);
        self.footer_scroll.set_visible(false);
        self.progress_bar.set_visible(false);
        self.progress_row.set_visible(true);
        self.img_app_icon.set_visible(false);
        self.img
            .set_icon_name(Some(crate::icons::symbolic(param.fallback_icon())));
        let volume = param.sync_tag.as_deref() == Some("volume_notif");
        let level = param.progress.unwrap_or(0).max(0) as u32;
        self.percentage.set_text(&format!("{level}%"));
        self.segmented.set_upper(if volume {
            f64::from(crate::devices::controls::OUTPUT_VOLUME_MAX)
        } else {
            100.
        });
        self.segmented.set_value(f64::from(level));
        self.segmented.set_muted(param.muted);
        for widget in [
            self.segmented.widget.upcast_ref::<gtk4::Widget>(),
            self.img.upcast_ref(),
            self.percentage.upcast_ref(),
        ] {
            if volume {
                style_volume(widget, level, param.muted);
            } else {
                clear_volume_style(widget);
            }
        }
    }

    fn update_icons(self: &Rc<Self>, param: &NotificationParam, cfg: &NotifyConfig) {
        let revision = self.icon_revision.get().wrapping_add(1);
        self.icon_revision.set(revision);
        self.icon_container.set_visible(cfg.image_always_visible);
        if !cfg.image_always_visible {
            return;
        }
        self.img.clear();
        self.img_app_icon.clear();
        self.img_app_icon.set_visible(false);

        let fallback = crate::icons::symbolic(param.fallback_icon());
        self.img.set_icon_name(Some(fallback));
        self.img.set_visible(true);

        // Resolve artwork independently of presentation. A replacement, expiry
        // or eviction invalidates pending work without retaining the card.
        let weak = Rc::downgrade(self);
        let raw = param.image_data.clone();
        let path = param.image_path.clone();
        let app = param.app_icon.clone();
        let desktop = param.desktop_entry.clone();
        let name = param.app_name.trim().to_ascii_lowercase();
        let size = 20 * self.img.scale_factor();
        glib::MainContext::ref_thread_default().spawn_local_with_priority(
            glib::Priority::DEFAULT_IDLE,
            async move {
                let current = || {
                    weak.upgrade()
                        .filter(|card| card.icon_revision.get() == revision)
                };
                if current().is_none() {
                    return;
                }
                let art = if let Some(raw) = raw {
                    gio::spawn_blocking(move || scale_raw(&raw, 20))
                        .await
                        .ok()
                        .flatten()
                        .map(Artwork::Pixels)
                } else if let Some(path) = path {
                    artwork(path, size).await
                } else {
                    None
                };
                let Some(card) = current() else { return };
                let has_art = art.is_some_and(|img| img.apply(&card.img));
                drop(card);
                let apply = |candidate: Option<Artwork>| {
                    let Some(card) = current() else { return true };
                    let target = if has_art {
                        &card.img_app_icon
                    } else {
                        &card.img
                    };
                    if candidate.is_some_and(|img| img.apply(target)) {
                        card.img_app_icon.set_visible(has_art);
                        return true;
                    }
                    false
                };
                if apply(artwork(app, size).await) {
                    return;
                }
                if !desktop.is_empty() {
                    let icon = gio::spawn_blocking(move || desktop_artwork(desktop, size))
                        .await
                        .ok()
                        .flatten();
                    if apply(icon) {
                        return;
                    }
                }
                apply(artwork(name, size).await);
            },
        );
    }

    fn update_inline_image(self: &Rc<Self>, src: Option<&str>, cfg: &NotifyConfig) {
        let revision = self.image_revision.get() + 1;
        self.image_revision.set(revision);
        self.body_image.set_paintable(None::<&gdk::Paintable>);
        self.body_image.set_visible(false);
        let Some(path) = src.and_then(|s| gio::File::for_commandline_arg(s).path()) else {
            return;
        };
        let max_w = cfg.body_image_width;
        let max_h = cfg.body_image_height;
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let loaded = gio::spawn_blocking(move || load_scaled_raw(&path, max_w, max_h))
                .await
                .ok()
                .flatten();
            if let Some(card) = weak.upgrade()
                && card.image_revision.get() == revision
                && let Some(raw) = loaded
            {
                let (w, h) = (raw.width, raw.height);
                if let Some(tex) = texture_from_raw(&raw, w.max(h)) {
                    card.body_image.set_paintable(Some(&tex));
                    card.body_image.set_size_request(w, h);
                    card.body_image.set_visible(true);
                }
            }
        });
    }

    fn stack_footer(&self, state: Option<(usize, bool)>, ui: &Rc<NotifyUi>, stack: &ToastStack) {
        let old = self.indicator.replace(state);
        if old == state {
            return;
        }
        let param = self.current_param.borrow();
        // Only the leading control belongs to the stack. Keep sender actions,
        // their focus and their callbacks intact across layer changes.
        if old.is_some()
            && let Some(indicator) = self.actions_box.first_child()
        {
            self.actions_box.remove(&indicator);
        }
        let Some((count, expanded)) = state else {
            if param.actions.is_empty() {
                self.update_actions(&param, &ui.on_action);
            } else if let Some(start) = self.actions_box.first_child() {
                start.set_visible(true);
            }
            return;
        };
        self.divider.set_visible(true);
        self.footer_scroll.set_visible(true);
        if !param.actions.is_empty()
            && let Some(start) = self.actions_box.first_child()
        {
            start.set_visible(false);
        }
        let button = Button::new();
        button.add_css_class("card-action");
        button.add_css_class("stack-indicator");
        button.set_halign(Align::Start);
        button.set_hexpand(true);
        let content = GtkBox::new(Orientation::Horizontal, 4);
        let text = if expanded {
            "Show less"
        } else if count == 1 {
            "+1 notification"
        } else {
            "+2 notifications"
        };
        content.append(&Label::new(Some(text)));
        if expanded {
            let icon = super::quick::quick_symbol("chevron-down", 14);
            icon.add_css_class("stack-up");
            content.append(&icon);
        }
        button.set_child(Some(&content));
        let weak = Rc::downgrade(ui);
        let target = stack.downgrade();
        button.connect_clicked(move |_| {
            if let Some((ui, stack)) = weak.upgrade().zip(target.upgrade()) {
                ui.toggle_stack(&stack);
            }
        });
        self.actions_box.prepend(&button);
        if param.actions.is_empty() && old.is_none() {
            let open = Button::new();
            open.add_css_class("card-action");
            open.set_child(Some(&super::quick::quick_symbol("arrow-up-right", 16)));
            open.set_tooltip_text(Some("Open Application"));
            let cb = ui.on_action.clone();
            let id = param.id;
            open.connect_clicked(move |_| cb(UiAction::Body { id }));
            self.actions_box.append(&open);
        }
    }

    fn update_actions(&self, param: &NotificationParam, on_action: &ActionCallback) {
        while let Some(child) = self.actions_box.first_child() {
            self.actions_box.remove(&child);
        }
        let has_actions = !param.actions.is_empty();
        self.divider.set_visible(has_actions);
        self.footer_scroll.set_visible(has_actions);
        if !has_actions {
            return;
        }
        let footer_start = GtkBox::new(Orientation::Horizontal, 5);
        footer_start.set_hexpand(true);
        if param.category == "screenshot.saved" {
            let check = Label::new(Some(crate::icons::glyph("circle-check")));
            check.add_css_class("saved-check");
            footer_start.append(&check);
            footer_start.append(&Label::new(Some("Saved locally")));
            footer_start.set_tooltip_markup(Some(&safe_pango_markup(&param.body)));
        }
        self.actions_box.append(&footer_start);
        let display = self.actions_box.display();
        let theme = IconTheme::for_display(&display);
        let id = param.id;
        for action in &param.actions {
            let (btn, tooltip) = if action.opens_application() {
                let btn = Button::new();
                btn.set_child(Some(&super::quick::quick_symbol("arrow-up-right", 16)));
                (btn, "Open Application")
            } else {
                let icon_name = recognized_action_icon(&action.label)
                    .map(crate::icons::symbolic)
                    .or_else(|| {
                        (param.action_icons && theme.has_icon(&action.id))
                            .then_some(action.id.as_str())
                    });
                let btn = match icon_name {
                    Some(icon) if theme.has_icon(icon) => Button::from_icon_name(icon),
                    _ => Button::with_label(&action.label),
                };
                (btn, action.label.as_str())
            };
            btn.add_css_class("card-action");
            btn.set_tooltip_text(Some(tooltip));
            btn.update_property(&[accessible::Property::Label(tooltip)]);
            let cb = on_action.clone();
            let action_id = action.id.clone();
            btn.connect_clicked(move |_| {
                cb(UiAction::Invoke {
                    id,
                    action: action_id.clone(),
                });
            });
            self.actions_box.append(&btn);
        }
    }
}

fn load_scaled_raw(path: &Path, max_w: i32, max_h: i32) -> Option<RawImageData> {
    let pb = gdk_pixbuf::Pixbuf::from_file_at_scale(path, max_w, max_h, true).ok()?;
    Some(RawImageData {
        width: pb.width(),
        height: pb.height(),
        rowstride: pb.rowstride(),
        has_alpha: pb.has_alpha(),
        bits_per_sample: pb.bits_per_sample(),
        data: pb.read_pixel_bytes(),
    })
}

fn scale_raw(raw: &RawImageData, size: i32) -> Option<RawImageData> {
    let pb = gdk_pixbuf::Pixbuf::from_bytes(
        &raw.data,
        gdk_pixbuf::Colorspace::Rgb,
        raw.has_alpha,
        raw.bits_per_sample,
        raw.width,
        raw.height,
        raw.rowstride,
    );
    let pb = if raw.width <= size && raw.height <= size {
        pb
    } else {
        pb.scale_simple(size, size, gdk_pixbuf::InterpType::Bilinear)?
    };
    Some(RawImageData {
        width: pb.width(),
        height: pb.height(),
        rowstride: pb.rowstride(),
        has_alpha: pb.has_alpha(),
        bits_per_sample: pb.bits_per_sample(),
        data: pb.read_pixel_bytes(),
    })
}

fn texture_from_raw(raw: &RawImageData, size: i32) -> Option<gdk::Texture> {
    let pb = gdk_pixbuf::Pixbuf::from_bytes(
        &raw.data,
        gdk_pixbuf::Colorspace::Rgb,
        raw.has_alpha,
        raw.bits_per_sample,
        raw.width,
        raw.height,
        raw.rowstride,
    );
    let scaled = if raw.width <= size && raw.height <= size {
        pb
    } else {
        pb.scale_simple(size, size, gdk_pixbuf::InterpType::Bilinear)?
    };
    Some(gdk::Texture::for_pixbuf(&scaled))
}

enum Artwork {
    Names(Vec<String>),
    Pixels(RawImageData),
}

impl Artwork {
    fn apply(self, target: &Image) -> bool {
        match self {
            Self::Names(names) => {
                let theme = IconTheme::for_display(&target.display());
                let Some(name) = names.iter().find(|n| theme.has_icon(n)) else {
                    return false;
                };
                target.set_icon_name(Some(name));
            }
            Self::Pixels(raw) => {
                let Some(texture) = texture_from_raw(&raw, raw.width.max(raw.height)) else {
                    return false;
                };
                target.set_paintable(Some(&texture));
            }
        }
        true
    }
}

fn file_artwork(path: &Path, size: i32) -> Option<Artwork> {
    if !path.is_file() {
        return None;
    }
    load_scaled_raw(path, size, size).map(Artwork::Pixels)
}

async fn artwork(name: String, size: i32) -> Option<Artwork> {
    if name.is_empty() {
        return None;
    }
    if Path::new(&name).is_absolute() || name.starts_with("file://") {
        gio::spawn_blocking(move || {
            file_artwork(&gio::File::for_commandline_arg(name).path()?, size)
        })
        .await
        .ok()
        .flatten()
    } else {
        Some(Artwork::Names(vec![name]))
    }
}

fn desktop_artwork(desktop: String, size: i32) -> Option<Artwork> {
    let id = format!("{}.desktop", desktop.trim_end_matches(".desktop"));
    if let Some(icon) = gio::DesktopAppInfo::new(&id).and_then(|app| app.icon()) {
        if let Some(file) = icon.downcast_ref::<gio::FileIcon>() {
            return file_artwork(&file.file().path()?, size);
        }
        if let Some(theme) = icon.downcast_ref::<gio::ThemedIcon>() {
            return Some(Artwork::Names(
                theme.names().iter().map(ToString::to_string).collect(),
            ));
        }
    }
    Some(Artwork::Names(vec![desktop]))
}

mod mpris;
use mpris::Players;

fn media_command(name: String, method: &'static str, args: Option<glib::Variant>) {
    glib::spawn_future_local(async move {
        if let Ok(conn) = gio::bus_get_future(gio::BusType::Session).await {
            let _ = conn
                .call_future(
                    Some(&name),
                    "/org/mpris/MediaPlayer2",
                    "org.mpris.MediaPlayer2.Player",
                    method,
                    args.as_ref(),
                    None,
                    gio::DBusCallFlags::NONE,
                    1000,
                )
                .await;
        }
    });
}

#[derive(Copy, Clone)]
enum Hardware {
    Volume,
    Microphone,
    Brightness,
}

impl Hardware {
    fn maximum(self) -> u32 {
        match self {
            Self::Volume => crate::devices::controls::OUTPUT_VOLUME_MAX,
            Self::Microphone | Self::Brightness => 100,
        }
    }

    fn read(self) -> Option<(u32, bool)> {
        match self {
            Self::Brightness => brightness::read_percent().ok().map(|n| (n, false)),
            _ => crate::devices::controls::volume_state(matches!(self, Self::Microphone))
                .ok()
                .map(|(n, muted, _)| (n, muted)),
        }
    }

    fn write(self, level: u32) -> crate::common::Result<()> {
        if matches!(self, Self::Brightness) {
            return brightness::set_percent(level);
        }
        let mut cmd = Command::new("pamixer");
        match self {
            Self::Volume => cmd.args([
                "--allow-boost",
                "--set-limit",
                &crate::devices::controls::OUTPUT_VOLUME_MAX.to_string(),
            ]),
            _ => cmd.arg("--default-source"),
        };
        if !cmd
            .arg("--set-volume")
            .arg(level.min(self.maximum()).to_string())
            .status()?
            .success()
        {
            return Err("Could not change audio level".into());
        }
        Ok(())
    }
}

type HardwareStateCallback = Rc<dyn Fn(u32, bool)>;

struct HardwareRow {
    kind: Hardware,
    root: GtkBox,
    icon: Label,
    scale: SegmentedControl,
    percent: Label,
    muted: Cell<bool>,
    mute_revision: Cell<u64>,
    reading_mute: Cell<bool>,
    syncing: Cell<bool>,
    revision: Cell<u64>,
    writing: Cell<bool>,
    pending: Cell<Option<u32>>,
    default_icon: String,
    on_state: RefCell<Option<HardwareStateCallback>>,
}

impl HardwareRow {
    fn new(
        parent: &GtkBox,
        kind: Hardware,
        default_icon: &str,
        sounds: &Rc<super::sound::Sounds>,
    ) -> Rc<Self> {
        let name = match kind {
            Hardware::Volume => "Output",
            Hardware::Microphone => "Microphone",
            Hardware::Brightness => "Brightness",
        };
        let icon = Label::new(Some(default_icon));
        icon.add_css_class("hardware-icon");
        icon.set_width_request(20);
        let control = if matches!(kind, Hardware::Brightness) {
            icon.clone().upcast::<gtk4::Widget>()
        } else {
            let btn = Button::new();
            btn.set_child(Some(&icon));
            let tip = format!("Toggle {name} mute");
            btn.set_tooltip_text(Some(&tip));
            btn.update_property(&[accessible::Property::Label(&tip)]);
            btn.connect_clicked(move |_| {
                gio::spawn_blocking(move || {
                    let mut cmd = Command::new("pamixer");
                    if matches!(kind, Hardware::Microphone) {
                        cmd.arg("--default-source");
                    }
                    let _ = cmd.arg("-t").status();
                });
            });
            btn.upcast()
        };
        let min = if matches!(kind, Hardware::Brightness) {
            5.0
        } else {
            0.0
        };
        let scale = SegmentedControl::new(true, min, f64::from(kind.maximum()));
        let (section, percent) = super::quick::hardware_section(name, &control, &scale);
        parent.append(&section);
        let row = Rc::new(Self {
            kind,
            root: section,
            icon,
            scale,
            percent,
            muted: Cell::default(),
            mute_revision: Cell::default(),
            reading_mute: Cell::default(),
            syncing: Cell::default(),
            revision: Cell::default(),
            writing: Cell::default(),
            pending: Cell::default(),
            default_icon: default_icon.into(),
            on_state: RefCell::default(),
        });
        let weak = Rc::downgrade(&row);
        let sounds = sounds.clone();
        row.scale.connect_value_changed(move |scale| {
            let Some(row) = weak.upgrade() else {
                return;
            };
            if row.syncing.get() {
                return;
            }
            let level = scale.value().round() as u32;
            row.render(level, row.muted.get());
            row.revision.set(row.revision.get() + 1);
            row.pending.set(Some(level));
            if row.writing.replace(true) {
                return;
            }
            let sounds = sounds.clone();
            glib::spawn_future_local(async move {
                while let Some(value) = row.pending.take() {
                    let error =
                        gio::spawn_blocking(move || kind.write(value).err().map(|e| e.to_string()))
                            .await
                            .ok()
                            .flatten();
                    if error.is_none() {
                        sounds.play(match kind {
                            Hardware::Volume => "volume",
                            Hardware::Microphone => "microphone",
                            Hardware::Brightness => "brightness",
                        });
                    }
                    row.scale.widget.set_tooltip_text(error.as_deref());
                    // Read back device rounding and failed writes from the system.
                    if let Ok(Some((level, muted))) = gio::spawn_blocking(move || kind.read()).await
                        && row.pending.get().is_none()
                    {
                        row.syncing.set(true);
                        row.scale.set_value(f64::from(level));
                        row.render(level, muted);
                        row.syncing.set(false);
                    }
                }
                row.writing.set(false);
            });
        });
        row
    }

    fn render(&self, level: u32, muted: bool) {
        self.percent.set_text(&format!("{level}%"));
        self.render_icon(level, muted);
    }

    fn refresh_mute(self: &Rc<Self>) {
        self.mute_revision
            .set(self.mute_revision.get().wrapping_add(1));
        if self.reading_mute.replace(true) {
            return;
        }
        let row = self.clone();
        let mic = matches!(row.kind, Hardware::Microphone);
        glib::spawn_future_local(async move {
            loop {
                let revision = row.mute_revision.get();
                let state =
                    gio::spawn_blocking(move || crate::devices::controls::volume_state(mic).ok())
                        .await;
                if revision == row.mute_revision.get() {
                    if !row.writing.get() {
                        row.root.set_sensitive(matches!(state, Ok(Some(_))));
                    }
                    if let Ok(Some((level, muted, _))) = state
                        && !row.writing.get()
                    {
                        row.root.set_sensitive(true);
                        row.syncing.set(true);
                        row.scale.set_value(f64::from(level));
                        row.render(level, muted);
                        row.syncing.set(false);
                    }
                    break;
                }
            }
            row.reading_mute.set(false);
        });
    }

    fn render_icon(&self, level: u32, muted: bool) {
        self.muted.set(muted);
        self.scale.set_muted(muted);
        if let Some(callback) = self.on_state.borrow().as_ref() {
            callback(level, muted);
        }
        self.icon.set_label(match (self.kind, muted, level) {
            (Hardware::Volume, true, _) => crate::icons::glyph("volume-x"),
            (Hardware::Volume, _, 0) => crate::icons::glyph("volume"),
            (Hardware::Volume, _, 0..=30) => crate::icons::glyph("volume-1"),
            (Hardware::Volume, _, 31..=60) => crate::icons::glyph("volume-2"),
            (Hardware::Microphone, true, _) => crate::icons::glyph("mic-off"),
            (Hardware::Brightness, _, 0..=30) => crate::icons::glyph("sun-dim"),
            (Hardware::Brightness, _, 70..) => crate::icons::glyph("sun"),
            _ => &self.default_icon,
        });
    }
}

struct ControlCenterWidgets {
    window: Window,
    motion: MotionBin,
    dnd_switch: Switch,
    dnd_updating: Rc<Cell<bool>>,
    mpris_revealer: gtk4::Revealer,
    mpris_art: Picture,
    art_url: RefCell<String>,
    media_revision: Cell<u64>,
    mpris_title: Label,
    mpris_subtitle: Label,
    mpris_progress: Scale,
    syncing_timeline: Rc<Cell<bool>>,
    mpris_elapsed: Label,
    mpris_duration: Label,
    mpris_play_btn: Button,
    mpris_timeline: GtkBox,
    mpris_state: Rc<RefCell<Players>>,
    mpris_pages: GtkBox,
    mpris_header: GtkBox,
    mpris_animation: Cell<u64>,
    mpris_loading: Cell<bool>,
    quick: Rc<super::quick::QuickSettings>,
    volume: Rc<HardwareRow>,
    mic: Rc<HardwareRow>,
    backlight: Rc<HardwareRow>,
    reading: Cell<bool>,
    audio_events: RefCell<Option<gio::Subprocess>>,
    count: Label,
    clear_button: Button,
    scroll_anchor: RefCell<Option<(ListBoxRow, f64, f64)>>,
    work_areas: RefCell<HashMap<gdk::Monitor, i32>>,
    root: GtkBox,
    available_height: Cell<i32>,
    height_limit: Cell<i32>,
    history_list: ListBox,
    history_scroll: ScrolledWindow,
    placeholder: GtkBox,
    history_cards: RefCell<HashMap<u32, Rc<CardHandle>>>,
}

impl Drop for ControlCenterWidgets {
    fn drop(&mut self) {
        self.stop_audio();
    }
}

impl ControlCenterWidgets {
    fn new(app: &Application, cfg: &NotifyConfig, on_action: ActionCallback) -> Rc<Self> {
        let window = Window::builder()
            .application(app)
            .decorated(false)
            .resizable(false)
            .build();
        window.add_css_class("arch-notify-surface");
        window.init_layer_shell();
        window.set_namespace(Some("nox-notification-center"));
        window.set_layer(match cfg.control_center_layer {
            SurfaceLayer::Overlay => Layer::Overlay,
            SurfaceLayer::Top => Layer::Top,
        });
        window.set_anchor(Edge::Top, true);
        window.set_keyboard_mode(KeyboardMode::Exclusive);

        let keys = EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let cb_esc = on_action.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                cb_esc(UiAction::SetPanelOpen(false));
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        window.add_controller(keys);

        let root = GtkBox::new(Orientation::Vertical, 0);
        root.add_css_class("control-center");
        root.set_overflow(Overflow::Hidden);
        window.set_width_request(cfg.control_center_width);
        let motion = MotionBin::new(&root);
        window.set_child(Some(&motion));

        // 1. DND
        let dnd_box = GtkBox::new(Orientation::Horizontal, 8);
        dnd_box.add_css_class("widget-dnd");
        let dnd_label = Label::new(Some(&cfg.dnd_text));
        dnd_label.set_xalign(0.0);
        dnd_label.set_hexpand(true);
        let dnd_switch = Switch::new();
        dnd_switch.set_valign(Align::Center);
        dnd_switch.update_property(&[accessible::Property::Label(&cfg.dnd_text)]);
        dnd_switch.set_tooltip_text(Some(&cfg.dnd_text));
        dnd_box.append(&Label::new(Some(crate::icons::glyph("moon"))));
        dnd_box.append(&dnd_label);
        dnd_box.append(&dnd_switch);
        root.append(&dnd_box);

        let dnd_updating = Rc::new(Cell::new(false));
        let cb_dnd = on_action.clone();
        let dnd_guard = dnd_updating.clone();
        dnd_switch.connect_state_set(move |_, active| {
            if !dnd_guard.get() {
                cb_dnd(UiAction::ToggleDnd(active));
            }
            glib::Propagation::Proceed
        });

        root.append(&Separator::new(Orientation::Horizontal));

        // 2. MPRIS
        let mpris_root = GtkBox::new(Orientation::Vertical, 0);
        mpris_root.add_css_class("widget-mpris");
        let media_section = GtkBox::new(Orientation::Vertical, 0);
        media_section.add_css_class("media-section");
        media_section.append(&mpris_root);
        media_section.append(&Separator::new(Orientation::Horizontal));
        let mpris_revealer = gtk4::Revealer::builder()
            .visible(false)
            .transition_type(gtk4::RevealerTransitionType::Crossfade)
            .child(&media_section)
            .build();
        root.append(&mpris_revealer);
        let mpris_overlay = GtkBox::new(Orientation::Horizontal, 8);
        mpris_root.append(&mpris_overlay);

        let artwork = gtk4::Overlay::new();
        artwork.set_valign(Align::Center);
        artwork.set_size_request(cfg.mpris_image_size, cfg.mpris_image_size);
        artwork.add_css_class("artwork");
        artwork.set_overflow(Overflow::Hidden);
        artwork.set_child(Some(&Image::from_icon_name(crate::icons::symbolic(
            "image-x-generic-symbolic",
        ))));
        let mpris_art = Picture::new();
        mpris_art.set_content_fit(gtk4::ContentFit::Cover);
        artwork.add_overlay(&mpris_art);
        mpris_overlay.append(&artwork);

        let mpris_info = GtkBox::new(Orientation::Vertical, 2);
        mpris_info.set_hexpand(true);
        mpris_info.set_valign(Align::Center);
        mpris_info.add_css_class("widget-mpris-info");
        mpris_overlay.append(&mpris_info);

        let mpris_title = Label::new(None);
        mpris_title.set_xalign(0.0);
        mpris_title.set_max_width_chars(1);
        mpris_title.set_ellipsize(pango::EllipsizeMode::End);
        mpris_title.add_css_class("widget-mpris-title");
        mpris_title.connect_label_notify(heading_weight);
        mpris_info.append(&mpris_title);

        let mpris_subtitle = Label::new(None);
        mpris_subtitle.set_xalign(0.0);
        mpris_subtitle.set_max_width_chars(1);
        mpris_subtitle.set_ellipsize(pango::EllipsizeMode::End);
        mpris_subtitle.add_css_class("widget-mpris-subtitle");
        mpris_info.append(&mpris_subtitle);

        let mpris_timeline = GtkBox::new(Orientation::Horizontal, 8);
        mpris_timeline.add_css_class("widget-mpris-timeline");
        mpris_root.append(&mpris_timeline);
        let mpris_elapsed = Label::new(Some("0:00"));
        let mpris_duration = Label::new(Some("0:00"));
        let mpris_progress = Scale::with_range(Orientation::Horizontal, 0.0, 1.0, 0.01);
        mpris_progress.set_hexpand(true);
        mpris_progress.update_property(&[accessible::Property::Label("Seek")]);
        mpris_timeline.append(&mpris_elapsed);
        mpris_timeline.append(&mpris_progress);
        mpris_timeline.append(&mpris_duration);

        let mpris_pages = GtkBox::new(Orientation::Horizontal, 0);
        mpris_pages.set_halign(Align::Center);
        mpris_pages.set_visible(false);
        mpris_pages.add_css_class("mpris-pages");
        mpris_root.append(&mpris_pages);

        let mpris_controls = GtkBox::new(Orientation::Horizontal, 10);
        mpris_controls.set_valign(Align::Center);
        mpris_overlay.append(&mpris_controls);

        let prev_btn =
            Button::from_icon_name(crate::icons::symbolic("media-skip-backward-symbolic"));
        let mpris_play_btn =
            Button::from_icon_name(crate::icons::symbolic("media-playback-start-symbolic"));
        mpris_play_btn.add_css_class("widget-mpris-play");
        let next_btn =
            Button::from_icon_name(crate::icons::symbolic("media-skip-forward-symbolic"));
        mpris_controls.append(&prev_btn);
        mpris_controls.append(&mpris_play_btn);
        mpris_controls.append(&next_btn);

        let mpris_state = Rc::new(RefCell::new(Players::default()));
        let seek_state = mpris_state.clone();
        let syncing_timeline = Rc::new(Cell::new(false));
        let seek_guard = syncing_timeline.clone();
        let elapsed = mpris_elapsed.clone();
        mpris_progress.connect_value_changed(move |scale| {
            if seek_guard.get() {
                return;
            }
            if let Some(s) = seek_state.borrow_mut().current_mut()
                && let Some(track) = &s.track_id
            {
                use glib::variant::ToVariant;
                s.position_us = (scale.value() * s.length_us as f64) as i64;
                s.sampled = Some(std::time::Instant::now());
                elapsed.set_text(&fmt_duration(s.position_us));
                media_command(
                    s.bus_name.clone(),
                    "SetPosition",
                    Some((track, s.position_us).to_variant()),
                );
            }
        });
        for (btn, method) in [
            (&prev_btn, "Previous"),
            (&mpris_play_btn, "PlayPause"),
            (&next_btn, "Next"),
        ] {
            let st = mpris_state.clone();
            btn.set_tooltip_text(Some(method));
            btn.connect_clicked(move |_| {
                if let Some(s) = st.borrow().current() {
                    media_command(s.bus_name.clone(), method, None);
                }
            });
        }

        let quick = super::quick::QuickSettings::new(app);
        let volume = HardwareRow::new(
            &quick.content,
            Hardware::Volume,
            &cfg.volume_label,
            &quick.sounds.engine,
        );
        volume.root.append(&quick.output.button);
        let mic = HardwareRow::new(
            &quick.content,
            Hardware::Microphone,
            &cfg.mic_label,
            &quick.sounds.engine,
        );
        mic.root.append(&quick.input.button);
        let display_backlights = GtkBox::new(Orientation::Vertical, 0);
        let backlight = HardwareRow::new(
            &display_backlights,
            Hardware::Brightness,
            &cfg.backlight_label,
            &quick.sounds.engine,
        );
        quick.append_keyboard_backlight(&display_backlights);
        quick.backlights.append(&display_backlights);

        // 4. Title + Clear All
        let title_box = GtkBox::new(Orientation::Horizontal, 8);
        title_box.add_css_class("widget-title");
        let title_label = Label::new(Some(&cfg.title_text));
        title_label.set_xalign(0.0);
        let count = Label::new(Some("0"));
        count.add_css_class("secondary");
        count.set_xalign(0.0);
        count.set_hexpand(true);
        let clear_btn = Button::new();
        clear_btn.set_child(Some(&Label::new(Some(&cfg.clear_button_text))));
        clear_btn.set_tooltip_text(Some("Clear all notifications"));
        clear_btn.update_property(&[accessible::Property::Label("Clear all notifications")]);
        let cb_clear = on_action.clone();
        clear_btn.connect_clicked(move |_| cb_clear(UiAction::ClearAll));
        title_box.append(&Label::new(Some(crate::icons::glyph("bell"))));
        title_box.append(&title_label);
        title_box.append(&count);
        title_box.append(&clear_btn);
        root.append(&title_box);

        // 5. Notifications history list
        let notifications_box = GtkBox::new(Orientation::Vertical, 0);
        notifications_box.add_css_class("widget-notifications");
        notifications_box.set_vexpand(true);
        root.append(&notifications_box);

        let history_scroll = ScrolledWindow::new();
        history_scroll.set_propagate_natural_height(false);
        history_scroll.set_vexpand(true);
        history_scroll.set_hscrollbar_policy(gtk4::PolicyType::Never);
        // External keeps the native vertical adjustment and input controllers,
        // without creating a visible scrollbar or allocating a gutter.
        history_scroll.set_vscrollbar_policy(gtk4::PolicyType::External);
        history_scroll.set_focusable(true);
        history_scroll.update_property(&[accessible::Property::Label("Notification history")]);
        // Page history from the panel when a focused control hasn't consumed the key.
        let page_keys = EventControllerKey::new();
        page_keys.set_propagation_phase(gtk4::PropagationPhase::Bubble);
        let adjustment = history_scroll.vadjustment();
        page_keys.connect_key_pressed(move |_, key, _, _| {
            let step = match key {
                gdk::Key::Page_Down => adjustment.page_increment(),
                gdk::Key::Page_Up => -adjustment.page_increment(),
                _ => return glib::Propagation::Proceed,
            };
            adjustment.set_value(adjustment.value() + step);
            glib::Propagation::Stop
        });
        window.add_controller(page_keys);
        history_scroll.set_margin_bottom(10);
        notifications_box.append(&history_scroll);

        let history_list = ListBox::new();
        history_list.set_selection_mode(SelectionMode::None);
        history_list.add_css_class("control-center-list");
        history_scroll.set_child(Some(&history_list));

        let placeholder = GtkBox::new(Orientation::Vertical, 8);
        placeholder.add_css_class("control-center-list-placeholder");
        placeholder.set_vexpand(true);
        placeholder.set_valign(Align::Center);
        let bell = Image::from_icon_name(crate::icons::symbolic("notifications-disabled-symbolic"));
        bell.set_pixel_size(24);
        placeholder.append(&bell);
        let primary = Label::new(Some("No notifications"));
        primary.add_css_class("empty-primary");
        placeholder.append(&primary);
        placeholder.append(&Label::new(Some("You're all caught up")));
        notifications_box.append(&placeholder);

        let cc = Rc::new(Self {
            window,
            motion,
            dnd_switch,
            dnd_updating,
            mpris_revealer,
            mpris_art,
            media_revision: Cell::default(),
            art_url: RefCell::default(),
            mpris_title,
            mpris_subtitle,
            mpris_progress,
            syncing_timeline,
            mpris_elapsed,
            mpris_duration,
            mpris_play_btn,
            mpris_timeline,
            mpris_state,
            mpris_pages,
            mpris_header: mpris_overlay,
            mpris_animation: Cell::default(),
            mpris_loading: Cell::default(),
            quick,
            volume,
            mic,
            backlight,
            reading: Cell::new(false),
            audio_events: RefCell::default(),
            count,
            clear_button: clear_btn,
            scroll_anchor: RefCell::default(),
            work_areas: RefCell::default(),
            root,
            available_height: Cell::new(600),
            height_limit: Cell::new(cfg.control_center_height),
            history_list,
            history_scroll,
            placeholder,
            history_cards: RefCell::new(HashMap::new()),
        });

        let weak = Rc::downgrade(&cc);
        // Crossfade reserves the full child size even when transparent.
        cc.mpris_revealer
            .connect_child_revealed_notify(move |section| {
                if !section.reveals_child() && !section.is_child_revealed() {
                    section.set_visible(false);
                    if let Some(cc) = weak.upgrade() {
                        cc.fit_history();
                    }
                }
            });
        let weak = Rc::downgrade(&cc);
        cc.window.connect_realize(move |window| {
            if let Some(surface) = window.surface() {
                let weak = weak.clone();
                surface.connect_enter_monitor(move |_, monitor| {
                    if let Some(cc) = weak.upgrade()
                        && let Some(height) = cc.work_areas.borrow().get(monitor)
                    {
                        cc.set_work_area(*height);
                    }
                });
            }
        });
        let weak = Rc::downgrade(&cc);
        app.connect_shutdown(move |_| {
            if let Some(cc) = weak.upgrade() {
                cc.stop_audio();
            }
        });
        cc.setup_pagination();
        cc.track_history_layout();
        cc.sync_placeholder();
        cc
    }

    fn sync_placeholder(&self) {
        let n = self.history_cards.borrow().len();
        self.count.set_text(&n.to_string());
        let empty = n == 0;
        self.clear_button.set_visible(!empty);
        if empty {
            self.scroll_anchor.take();
            self.history_scroll.vadjustment().set_value(0.0);
        }
        self.placeholder.set_visible(empty);
        self.history_scroll.set_visible(!empty);
        self.fit_history();
    }

    fn set_work_area(&self, height: i32) {
        let usable = height - self.window.margin(Edge::Top) - self.window.margin(Edge::Bottom);
        self.available_height.set(usable.max(0) * 3 / 4);
        self.fit_history();
    }

    // Capture a row in list coordinates, including its partially scrolled offset.
    // One anchor covers all mutations batched into the same GTK allocation.
    fn row_top(&self, row: &ListBoxRow) -> f64 {
        row.compute_bounds(&self.history_list)
            .map_or(0.0, |r| f64::from(r.y()))
    }

    fn remember_anchor(&self) {
        if !self.history_scroll.is_mapped() || self.scroll_anchor.borrow().is_some() {
            return;
        }
        let value = self.history_scroll.vadjustment().value();
        if value > 0.0
            && let Some(row) = self
                .history_list
                .row_at_y(value as i32)
                .or_else(|| self.history_list.row_at_y(value as i32 + 8))
        {
            let top = self.row_top(&row);
            self.scroll_anchor.replace(Some((row, top, value - top)));
        }
    }

    fn anchor_before_removal(&self, removed: &ListBoxRow) {
        self.remember_anchor();
        let mut anchor = self.scroll_anchor.borrow_mut();
        if let Some((row, top, offset)) = anchor.as_ref()
            && row == removed
        {
            let value = top + offset;
            *anchor = row
                .next_sibling()
                .or_else(|| row.prev_sibling())
                .and_downcast::<ListBoxRow>()
                .map(|neighbor| {
                    let top = self.row_top(&neighbor);
                    (neighbor, top, value - top)
                });
        }
    }

    fn track_history_layout(self: &Rc<Self>) {
        let handlers = Rc::new(RefCell::new(None));
        let connected = handlers.clone();
        let weak = Rc::downgrade(self);
        self.history_scroll.connect_map(move |scroll| {
            let Some(clock) = scroll.frame_clock() else {
                return;
            };
            let before = weak.clone();
            let capture = clock.connect_before_paint(move |_| {
                if let Some(cc) = before.upgrade() {
                    cc.remember_anchor();
                }
            });
            let after = weak.clone();
            // Run after GTK allocation but before paint. This also catches late
            // image loads and changes to the heights of wrapped descriptions.
            let restore = clock.connect_local("layout", true, move |_| {
                if let Some(cc) = after.upgrade()
                    && let Some((row, old_top, offset)) = cc.scroll_anchor.take()
                    && row.parent().is_some()
                    && cc.row_top(&row) != old_top
                {
                    cc.history_scroll
                        .vadjustment()
                        .set_value(cc.row_top(&row) + offset);
                }
                None
            });
            let cleanup = weak.clone();
            let finish = clock.connect_after_paint(move |_| {
                if let Some(cc) = cleanup.upgrade() {
                    cc.scroll_anchor.take();
                }
            });
            connected.replace(Some((clock, [capture, restore, finish])));
        });
        let weak = Rc::downgrade(self);
        self.history_scroll.connect_unmap(move |_| {
            if let Some((clock, ids)) = handlers.take() {
                for id in ids {
                    clock.disconnect(id);
                }
            }
            if let Some(cc) = weak.upgrade() {
                cc.scroll_anchor.take();
            }
        });
    }

    fn fit_history(&self) {
        // The non-list siblings include the visible sections and their separators.
        let mut fixed = 2 + self.history_scroll.margin_bottom();
        let mut child = self.root.first_child();
        while let Some(widget) = child {
            if widget.is_visible() && !widget.has_css_class("widget-notifications") {
                fixed += widget
                    .measure(Orientation::Vertical, self.window.width_request() - 2)
                    .1;
            }
            child = widget.next_sibling();
        }
        // Use the same work-area limit for the initial and populated panel.
        // History scrolls inside this space instead of growing the window.
        let height = self.available_height.get().min(self.height_limit.get());
        self.window
            .set_height_request(height + TOKENS.popup_enter_offset);
        self.history_scroll
            .set_max_content_height((height - fixed).max(1));
    }

    fn stop_audio(&self) {
        if let Some(child) = self.audio_events.borrow_mut().take() {
            child.force_exit();
        }
    }

    fn watch_audio(self: &Rc<Self>) {
        if self.audio_events.borrow().is_some() {
            return;
        }
        let launcher = gio::SubprocessLauncher::new(gio::SubprocessFlags::STDOUT_PIPE);
        launcher.setenv("LC_ALL", "C", true);
        let parent = rustix::process::getpid();
        launcher.set_child_setup(move || {
            // Only syscalls here: this runs between fork and exec. Also cover
            // abnormal daemon/test exits and the race before PDEATHSIG is set.
            use rustix::process::{self, Signal};
            if process::set_parent_process_death_signal(Some(Signal::TERM)).is_err()
                || process::getppid() != Some(parent)
            {
                let _ = process::kill_process(process::getpid(), Signal::KILL);
            }
        });
        let Ok(child) = launcher.spawn(&["pactl".as_ref(), "subscribe".as_ref()]) else {
            return;
        };
        let stream =
            gio::DataInputStream::new(&child.stdout_pipe().expect("requested stdout pipe"));
        self.audio_events.replace(Some(child.clone()));
        self.volume.refresh_mute();
        self.mic.refresh_mute();
        self.quick.output.refresh();
        self.quick.input.refresh();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Ok(Some(line)) = stream.read_line_utf8_future(glib::Priority::DEFAULT).await {
                let Some(cc) = weak.upgrade() else {
                    child.force_exit();
                    break;
                };
                // Server changes include switching the default sink or source.
                let server = line.contains(" on server ");
                if server {
                    cc.quick.sounds.engine.output_changed();
                }
                if server || line.contains(" on sink ") {
                    cc.volume.refresh_mute();
                    cc.quick.output.refresh();
                }
                if server || line.contains(" on source ") {
                    cc.mic.refresh_mute();
                    cc.quick.input.refresh();
                }
            }
            if let Some(cc) = weak.upgrade()
                && cc.audio_events.borrow().as_ref() == Some(&child)
            {
                cc.audio_events.take();
            }
        });
    }

    // Backlight sysfs does not reliably emit change notifications. Retain the
    // existing visible-panel refresh for it; audio uses pactl events instead.
    fn refresh_brightness(self: &Rc<Self>) {
        let row = self.backlight.clone();
        if row.writing.get() || row.syncing.get() {
            return;
        }
        let revision = row.revision.get();
        glib::spawn_future_local(async move {
            if let Ok(Some((level, muted))) =
                gio::spawn_blocking(|| Hardware::Brightness.read()).await
                && row.revision.get() == revision
                && !row.writing.get()
            {
                row.root.set_sensitive(true);
                row.syncing.set(true);
                row.scale.set_value(f64::from(level));
                row.render(level, muted);
                row.syncing.set(false);
            }
        });
    }

    fn refresh_hardware(self: &Rc<Self>) {
        if self.reading.replace(true) {
            return;
        }
        let cc = self.clone();
        let rows = [cc.volume.clone(), cc.mic.clone(), cc.backlight.clone()];
        let mute_revisions = rows.each_ref().map(|row| row.mute_revision.get());
        let revisions = rows.each_ref().map(|row| row.revision.get());
        glib::spawn_future_local(async move {
            let values = gio::spawn_blocking(|| {
                [
                    Hardware::Volume.read(),
                    Hardware::Microphone.read(),
                    Hardware::Brightness.read(),
                ]
            })
            .await;
            if let Ok(values) = values {
                for (((row, revision), mute_revision), value) in
                    rows.iter().zip(revisions).zip(mute_revisions).zip(values)
                {
                    if row.revision.get() != revision || row.writing.get() {
                        continue;
                    }
                    row.root.set_sensitive(value.is_some());
                    if let Some((level, muted)) = value {
                        row.root.set_visible(true);
                        row.syncing.set(true);
                        row.scale.set_value(f64::from(level));
                        let muted = if row.mute_revision.get() == mute_revision
                            && !row.reading_mute.get()
                        {
                            muted
                        } else {
                            row.muted.get()
                        };
                        row.render(level, muted);
                        row.syncing.set(false);
                    } else {
                        row.percent.set_text("—");
                        row.root.set_tooltip_text(Some("Hardware unavailable"));
                    }
                }
                cc.fit_history();
            }
            cc.reading.set(false);
        });
    }

    fn set_artwork(self: &Rc<Self>, url: String) {
        if *self.art_url.borrow() == url {
            return;
        }
        *self.art_url.borrow_mut() = url.clone();
        self.mpris_art.set_paintable(None::<&gdk::Texture>);
        if url.is_empty() {
            return;
        }
        let cc = self.clone();
        let size = cc.mpris_art.parent().map_or(44, |w| w.width_request());
        glib::spawn_future_local(async move {
            let file = gio::File::for_commandline_arg(&url);
            let Ok(stream) = file.read_future(glib::Priority::DEFAULT).await else {
                return;
            };
            if let Ok(image) =
                gdk_pixbuf::Pixbuf::from_stream_at_scale_future(&stream, size, size, true).await
                && *cc.art_url.borrow() == url
            {
                cc.mpris_art
                    .set_paintable(Some(&gdk::Texture::for_pixbuf(&image)));
            }
        });
    }

    fn update_mpris_timeline(&self, pos_us: i64, len_us: i64) {
        self.mpris_timeline
            .set_opacity(if len_us > 0 { 1.0 } else { 0.0 });
        if len_us > 0 {
            self.mpris_timeline.set_visible(true);
            self.syncing_timeline.set(true);
            self.mpris_progress
                .set_value((pos_us as f64 / len_us as f64).clamp(0.0, 1.0));
            self.syncing_timeline.set(false);
            self.mpris_elapsed.set_text(&fmt_duration(pos_us));
            self.mpris_duration.set_text(&fmt_duration(len_us));
        } else {
            self.mpris_timeline
                .set_visible(self.mpris_pages.is_visible());
        }
    }
}

fn fmt_duration(us: i64) -> String {
    let secs = (us.max(0) / 1_000_000) as u64;
    format!("{}:{:02}", secs / 60, secs % 60)
}

pub struct NotifyUi {
    tooltip_guard: Rc<RefCell<Option<crate::waybar::tooltips::Guard>>>,
    panel_revision: Cell<u64>,
    config: RefCell<NotifyConfig>,
    user_provider: CssProvider,
    popup_window: Window,
    stack: super::toasts::ToastStack,
    osd_window: Window,
    osd_motion: MotionBin,
    osd_card: RefCell<Option<Rc<CardHandle>>>,
    osd_id: Cell<Option<u32>>,
    popup_cards: RefCell<HashMap<u32, (Rc<CardHandle>, ToastStack)>>,
    other_stacks: RefCell<Vec<(Window, ToastStack)>>,
    stack_backdrops: RefCell<Vec<Window>>,
    popup_timers: RefCell<HashMap<u32, Rc<Timer>>>,
    control_center: Rc<ControlCenterWidgets>,
    backdrops: RefCell<Vec<Window>>,
    on_action: ActionCallback,
    _mpris_subs: RefCell<Vec<gio::SignalSubscription>>,
}

impl NotifyUi {
    pub fn new(app: &Application, cfg: NotifyConfig, on_action: ActionCallback) -> Rc<Self> {
        let user_provider = CssProvider::new();

        if let Some(display) = gdk::Display::default() {
            crate::icons::setup(&display);
            gtk4::style_context_add_provider_for_display(
                &display,
                &user_provider,
                gtk4::STYLE_PROVIDER_PRIORITY_USER,
            );
        }

        let popup_window = Window::builder()
            .application(app)
            .decorated(false)
            .resizable(false)
            .build();
        popup_window.add_css_class("arch-notify-surface");
        popup_window.init_layer_shell();
        popup_window.set_namespace(Some("nox-notification-popup"));
        popup_window.set_keyboard_mode(KeyboardMode::None);

        let stack = super::toasts::ToastStack::new();
        Self::wrap_stack(&popup_window, &stack);

        let osd_window = Window::builder()
            .application(app)
            .decorated(false)
            .resizable(false)
            .focusable(false)
            .build();
        osd_window.add_css_class("arch-notify-surface");
        osd_window.init_layer_shell();
        osd_window.set_namespace(Some("arch-system-osd"));
        osd_window.set_keyboard_mode(KeyboardMode::None);
        osd_window.set_layer(Layer::Overlay);
        // Ignore reserved Waybar space so the midpoint is the physical output center.
        osd_window.set_exclusive_zone(-1);
        let osd_content = GtkBox::new(Orientation::Vertical, 0);
        let osd_motion = MotionBin::new(&osd_content);
        osd_window.set_child(Some(&osd_motion));

        let control_center = ControlCenterWidgets::new(app, &cfg, on_action.clone());
        let tooltip_guard = Rc::new(RefCell::new(None));
        let release = tooltip_guard.clone();
        control_center.window.connect_hide(move |_| {
            release.borrow_mut().take();
        });
        let ui = Rc::new(Self {
            tooltip_guard,
            panel_revision: Cell::new(0),
            config: RefCell::new(cfg.clone()),
            user_provider,
            popup_window,
            stack,
            osd_window,
            osd_motion,
            osd_id: Cell::default(),
            osd_card: RefCell::default(),
            popup_cards: RefCell::new(HashMap::new()),
            other_stacks: Default::default(),
            stack_backdrops: Default::default(),
            popup_timers: RefCell::new(HashMap::new()),
            control_center,
            backdrops: RefCell::default(),
            on_action,
            _mpris_subs: RefCell::new(Vec::new()),
        });

        let weak = Rc::downgrade(&ui);
        ui.control_center.window.connect_hide(move |_| {
            if let Some(ui) = weak.upgrade() {
                for backdrop in ui.backdrops.borrow().iter() {
                    backdrop.set_visible(false);
                }
            }
        });
        let weak = Rc::downgrade(&ui);
        ui.control_center
            .quick
            .on_foreign_popup
            .replace(Some(Rc::new(move || {
                if let Some(ui) = weak.upgrade()
                    && ui.control_center.motion.opened()
                {
                    (ui.on_action)(UiAction::SetPanelOpen(false));
                }
            })));
        ui.apply_window_geometry(&cfg);
        ui.reload_css();
        // Warm the renderer and GTK's lazy icon index without mapping a layer.
        // Otherwise the first hardware adjustment pays for a full theme scan.
        let weak = Rc::downgrade(&ui);
        glib::idle_add_local_once(move || {
            if let Some(ui) = weak.upgrade() {
                WidgetExt::realize(&ui.osd_window);
                WidgetExt::realize(&ui.popup_window);
                // Yield to any Notify calls that arrived during renderer setup.
                // GTK can take a full frame or more to index large icon themes.
                let display = WidgetExt::display(&ui.osd_window);
                glib::idle_add_local_once(move || {
                    IconTheme::for_display(&display).has_icon(crate::icons::symbolic("volume-x"));
                });
            }
        });
        ui.setup_mpris_watchers();
        // Keep visible OSD feedback synchronized without creating notifications or
        // extending their lifetime when another application changes audio.
        for (row, tag) in [
            (&ui.control_center.volume, "volume_notif"),
            (&ui.control_center.mic, "microphone_notif"),
        ] {
            let weak = Rc::downgrade(&ui);
            row.on_state.replace(Some(Rc::new(move |level, muted| {
                if let Some(ui) = weak.upgrade() {
                    if ui.osd_id.get().is_some()
                        && let Some(card) = ui.osd_card.borrow().as_ref()
                    {
                        let mut param = card.current_param.borrow().clone();
                        if param.sync_tag.as_deref() == Some(tag) {
                            param.progress = Some(level as i32);
                            param.muted = muted;
                            card.update(param, &ui.config.borrow(), &ui.on_action);
                        }
                    }
                }
            })));
        }
        ui.control_center.watch_audio();
        ui
    }

    fn wrap_stack(window: &Window, stack: &ToastStack) {
        let scroll = ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .vscrollbar_policy(gtk4::PolicyType::Automatic)
            .propagate_natural_height(true)
            .overlay_scrolling(true)
            .child(stack)
            .build();
        window.set_child(Some(&scroll));
    }
    fn popup_geometry(window: &Window, cfg: &NotifyConfig) {
        window.set_layer(match cfg.layer {
            SurfaceLayer::Overlay => Layer::Overlay,
            SurfaceLayer::Top => Layer::Top,
        });
        window.set_anchor(Edge::Top, cfg.position_y == PositionY::Top);
        window.set_anchor(Edge::Bottom, cfg.position_y == PositionY::Bottom);
        window.set_anchor(Edge::Left, cfg.position_x == PositionX::Left);
        window.set_anchor(Edge::Right, cfg.position_x == PositionX::Right);
        window.set_margin(Edge::Top, 4);
        window.set_margin(Edge::Right, 8);
    }
    fn apply_window_geometry(&self, cfg: &NotifyConfig) {
        Self::popup_geometry(&self.popup_window, cfg);
        for (window, _) in self.other_stacks.borrow().iter() {
            Self::popup_geometry(window, cfg);
        }
        let cc = &self.control_center.window;
        cc.set_width_request(cfg.control_center_width);
        self.control_center
            .height_limit
            .set(cfg.control_center_height);
        self.control_center.fit_history();
        cc.set_layer(match cfg.control_center_layer {
            SurfaceLayer::Overlay => Layer::Overlay,
            SurfaceLayer::Top => Layer::Top,
        });
    }

    fn setup_mpris_watchers(self: &Rc<Self>) {
        let Ok(conn) = bus::connect(gio::BusType::Session) else {
            return;
        };
        let weak = Rc::downgrade(self);
        let sub_props = bus::watch_properties(
            &conn,
            None,
            "/org/mpris/MediaPlayer2",
            "org.mpris.MediaPlayer2.Player",
            move || {
                if let Some(ui) = weak.upgrade()
                    && ui.control_center.motion.opened()
                {
                    ui.control_center.refresh_mpris();
                }
            },
        );
        let weak2 = Rc::downgrade(self);
        let sub_owners = bus::watch_owners(&conn, move |name| {
            if name.starts_with("org.mpris.MediaPlayer2.")
                && let Some(ui) = weak2.upgrade()
                && ui.control_center.motion.opened()
            {
                ui.control_center.refresh_mpris();
            }
        });
        let weak = Rc::downgrade(self);
        let seeked = conn.subscribe_to_signal(
            None,
            Some("org.mpris.MediaPlayer2.Player"),
            Some("Seeked"),
            Some("/org/mpris/MediaPlayer2"),
            None,
            gio::DBusSignalFlags::NONE,
            move |_| {
                if let Some(ui) = weak.upgrade()
                    && ui.control_center.motion.opened()
                {
                    ui.control_center.refresh_mpris();
                }
            },
        );
        *self._mpris_subs.borrow_mut() = vec![sub_props, sub_owners, seeked];

        let weak_tick = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_secs(1), move || {
            let Some(ui) = weak_tick.upgrade() else {
                return ControlFlow::Break;
            };
            if ui.control_center.quick.is_open() {
                ui.control_center.watch_audio();
                ui.control_center.refresh_brightness();
                ui.control_center.quick.refresh_fcitx();
            }
            if ui.control_center.motion.opened() {
                let state = ui.control_center.mpris_state.borrow();
                if let Some(s) = state.current()
                    && s.playing()
                    && s.length_us > 0
                {
                    ui.control_center
                        .update_mpris_timeline(s.position(), s.length_us);
                }
            }
            ControlFlow::Continue
        });
    }

    pub(super) fn sounds(&self) -> Rc<super::sound::Sounds> {
        self.control_center.quick.sounds.engine.clone()
    }
    pub(super) fn sync_sounds(&self) {
        self.control_center.quick.sounds.sync();
    }

    pub fn reload_css(&self) {
        if let Some(path) = css_path() {
            self.user_provider.load_from_path(&path);
        } else {
            self.user_provider.load_from_string(
                &include_str!("../../../.config/arch/notifications/style.css").replace(
                    r#"@import url("../../waybar/popup.css");"#,
                    include_str!("../../../.config/waybar/popup.css"),
                ),
            );
        }
    }

    pub fn update_config(&self, cfg: NotifyConfig) {
        self.apply_window_geometry(&cfg);
        *self.config.borrow_mut() = cfg;
    }

    pub fn set_dnd(&self, dnd: bool) {
        self.control_center.dnd_updating.set(true);
        self.control_center.dnd_switch.set_active(dnd);
        self.control_center.dnd_updating.set(false);
    }

    pub(super) fn dismiss_quick_settings(&self) {
        if self.control_center.quick.is_open() {
            self.control_center.quick.close();
        }
    }

    pub(super) fn finish_popup_handoff(&self) {
        // Hyprland can clear an incoming Qt grab when the previous exclusive
        // GTK layer unmaps later. Complete that layer removal before dispatch.
        self.control_center.quick.window.set_visible(false);
        self.control_center.window.set_visible(false);
    }

    pub(super) fn toggle_quick_settings(self: &Rc<Self>, anchor: Anchor) {
        self.collapse_stacks();
        self.control_center.quick.toggle_at(anchor);
        if self.control_center.quick.is_open() {
            (self.on_action)(UiAction::SetPanelOpen(false));
            self.control_center.watch_audio();
            self.control_center.refresh_hardware();
        }
    }

    pub(super) fn set_panel_open(self: &Rc<Self>, open: bool, anchor: Option<Anchor>) -> bool {
        let panel = &self.control_center.window;
        let motion = &self.control_center.motion;
        if open == motion.opened() {
            return true;
        }
        let revision = self.panel_revision.get().wrapping_add(1);
        self.panel_revision.set(revision);
        if open {
            let weak = Rc::downgrade(self);
            glib::spawn_future_local(async move {
                match crate::waybar::tooltips::Guard::acquire_async("custom-notifications").await {
                    Ok(guard) => {
                        if let Some(ui) = weak.upgrade()
                            && ui.panel_revision.get() == revision
                        {
                            *ui.tooltip_guard.borrow_mut() = Some(guard);
                        }
                    }
                    Err(error) => eprintln!("arch: tooltip suppression: {error}"),
                }
            });
            self.control_center.quick.close();
            // Catch outside clicks without changing the panel's geometry or
            // intercepting input when it is closed.
            let monitors: Vec<_> = WidgetExt::display(panel)
                .monitors()
                .iter::<gdk::Monitor>()
                .flatten()
                .collect();
            let anchor = anchor.unwrap_or_else(|| Anchor {
                screen: String::new(),
                distance: None,
                left: None,
                bottom: false,
            });
            let output = monitors
                .iter()
                .find(|m| m.connector().as_deref() == Some(&anchor.screen));
            panel.set_monitor(output);
            anchor.apply(panel);
            let bottom = anchor.bottom;
            self.control_center
                .work_areas
                .borrow_mut()
                .retain(|monitor, _| monitors.contains(monitor));
            self.backdrops.borrow_mut().retain(|backdrop| {
                let keep = backdrop
                    .monitor()
                    .is_some_and(|monitor| monitors.contains(&monitor));
                if !keep {
                    backdrop.close();
                }
                keep
            });
            for monitor in monitors {
                if let Some(backdrop) = self
                    .backdrops
                    .borrow()
                    .iter()
                    .find(|backdrop| backdrop.monitor().as_ref() == Some(&monitor))
                {
                    backdrop.set_layer(panel.layer());
                    backdrop.present();
                    backdrop_input(backdrop, true);
                    continue;
                }
                let backdrop = Window::new();
                backdrop.add_css_class("arch-notify-backdrop");
                // An empty transparent GTK window can skip its first Wayland
                // buffer. Submit a clear frame so it still receives clicks.
                let clear_surface = gtk4::DrawingArea::new();
                clear_surface.set_draw_func(|_, cr, _, _| {
                    cr.set_operator(gtk4::cairo::Operator::Clear);
                    let _ = cr.paint();
                });
                backdrop.set_child(Some(&clear_surface));
                backdrop.init_layer_shell();
                backdrop.set_namespace(Some("arch-notify-backdrop"));
                backdrop.set_monitor(Some(&monitor));
                backdrop.set_layer(panel.layer());
                backdrop.set_keyboard_mode(KeyboardMode::None);
                let cc = self.control_center.clone();
                let output = monitor.clone();
                clear_surface.connect_resize(move |_, _, height| {
                    let display = WidgetExt::display(&cc.window);
                    cc.work_areas.borrow_mut().insert(output.clone(), height);
                    if cc
                        .window
                        .surface()
                        .and_then(|s| display.monitor_at_surface(&s))
                        .as_ref()
                        .is_none_or(|monitor| monitor == &output)
                    {
                        cc.set_work_area(height);
                    }
                });
                for edge in [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom] {
                    backdrop.set_anchor(edge, true);
                }
                let click = gtk4::GestureClick::new();
                click.set_button(0);
                let close = self.on_action.clone();
                click.connect_released(move |_, _, _, _| close(UiAction::SetPanelOpen(false)));
                backdrop.add_controller(click);
                backdrop.present();
                self.backdrops.borrow_mut().push(backdrop);
            }
            self.hide_all_popups();
            self.control_center.watch_audio();
            self.control_center.refresh_hardware();
            self.control_center.refresh_mpris();
            motion.popup(panel, true, bottom);
        } else {
            self.control_center
                .media_revision
                .set(self.control_center.media_revision.get().wrapping_add(1));
            self.tooltip_guard.borrow_mut().take();
            for backdrop in self.backdrops.borrow().iter() {
                backdrop_input(backdrop, false);
            }
            motion.popup(panel, false, panel.is_anchor(Edge::Bottom));
        }
        true
    }

    fn stack_for_output(self: &Rc<Self>, cfg: &NotifyConfig) -> (Window, ToastStack) {
        let monitor = self.control_center.quick.feedback_monitor();
        // Reuse the matching output before recycling a disconnected primary.
        if let Some(found) = self
            .other_stacks
            .borrow()
            .iter()
            .find(|(w, _)| w.monitor() == monitor)
            .cloned()
        {
            return found;
        }
        let pair =
            if self.popup_window.monitor().is_none() || self.popup_window.monitor() == monitor {
                (self.popup_window.clone(), self.stack.clone())
            } else {
                let window = Window::builder().decorated(false).resizable(false).build();
                window.set_application(self.popup_window.application().as_ref());
                window.add_css_class("arch-notify-surface");
                window.init_layer_shell();
                window.set_namespace(Some("nox-notification-popup"));
                window.set_keyboard_mode(KeyboardMode::None);
                let stack = ToastStack::new();
                Self::wrap_stack(&window, &stack);
                Self::popup_geometry(&window, cfg);
                (window, stack)
            };
        let (window, stack) = &pair;
        if window != &self.popup_window {
            self.other_stacks.borrow_mut().push(pair.clone());
        }
        if window.monitor() != monitor
            && let Some(m) = monitor
        {
            window.set_monitor(Some(&m));
            let scroll = window.child().and_downcast::<ScrolledWindow>().unwrap();
            let fit = |m: &gdk::Monitor, s: &ScrolledWindow| {
                s.set_max_content_height((m.geometry().height() - 80).max(1))
            };
            fit(&m, &scroll);
            let weak = scroll.downgrade();
            m.connect_geometry_notify(move |m| {
                if let Some(s) = weak.upgrade() {
                    fit(m, &s)
                }
            });
            let weak = Rc::downgrade(self);
            let target = stack.downgrade();
            m.connect_invalidate(move |_| {
                if let Some((ui, stack)) = weak.upgrade().zip(target.upgrade()) {
                    for id in stack.ids() {
                        ui.expire_visible(id);
                    }
                    ui.other_stacks.borrow_mut().retain(|(w, s)| {
                        if s == &stack {
                            w.close();
                            false
                        } else {
                            true
                        }
                    });
                    if stack == ui.stack {
                        ui.popup_window.set_monitor(None);
                    }
                }
            });
        }
        pair
    }
    fn expire_visible(self: &Rc<Self>, id: u32) {
        self.hide_popup(id);
        (self.on_action)(UiAction::Close {
            id,
            reason: super::model::REASON_EXPIRED,
        });
    }
    pub(super) fn visible_toast(&self, id: u32) -> bool {
        self.popup_cards.borrow().contains_key(&id)
    }
    fn sync_stack(self: &Rc<Self>, stack: &ToastStack) {
        let ids = stack.ids();
        if ids.is_empty() && stack.expanded() {
            stack.expand(false);
            self.hide_stack_backdrops();
        }
        let cards = self.popup_cards.borrow();
        for (i, id) in ids.iter().enumerate() {
            if let Some((card, _)) = cards.get(id) {
                if let Some(timer) = self.popup_timers.borrow().get(id) {
                    timer.set(Pause::Expanded, stack.expanded());
                }
                card.stack_footer(
                    (i == 0 && (ids.len() > 1 || stack.expanded()))
                        .then_some((ids.len() - 1, stack.expanded())),
                    self,
                    stack,
                );
            }
        }
    }
    fn hide_stack_backdrops(&self) {
        for window in self.stack_backdrops.borrow().iter() {
            window.set_visible(false);
        }
    }
    fn collapse_stacks(self: &Rc<Self>) {
        self.hide_stack_backdrops();
        for stack in
            std::iter::once(&self.stack).chain(self.other_stacks.borrow().iter().map(|(_, s)| s))
        {
            if stack.expanded() {
                stack.expand(false);
                self.sync_stack(stack);
            }
        }
    }
    fn toggle_stack(self: &Rc<Self>, stack: &ToastStack) {
        let open = !stack.expanded();
        self.collapse_stacks();
        if !open || stack.ids().len() < 2 {
            return;
        }
        stack.expand(true);
        self.sync_stack(stack);
        let owner = stack.root().and_downcast::<Window>().unwrap();
        let mut guards = self.stack_backdrops.borrow_mut();
        guards.retain(|w| {
            if w.monitor().is_some_and(|m| m.is_valid()) {
                true
            } else {
                w.close();
                false
            }
        });
        for monitor in WidgetExt::display(&owner)
            .monitors()
            .iter::<gdk::Monitor>()
            .flatten()
        {
            let guard = guards
                .iter()
                .find(|w| w.monitor().as_ref() == Some(&monitor))
                .cloned()
                .unwrap_or_else(|| {
                    let w = Window::new();
                    w.add_css_class("arch-notify-backdrop");
                    w.init_layer_shell();
                    w.set_namespace(Some("nox-stack-backdrop"));
                    w.set_monitor(Some(&monitor));
                    w.set_layer(Layer::Top);
                    // Submit a transparent buffer even when there is nothing to paint.
                    // Its allocation also gives the compositor's actual usable height.
                    let surface = gtk4::DrawingArea::new();
                    surface.set_draw_func(|_, cr, _, _| {
                        cr.set_operator(gtk4::cairo::Operator::Clear);
                        let _ = cr.paint();
                    });
                    let weak = Rc::downgrade(self);
                    let output = monitor.clone();
                    surface.connect_resize(move |_, _, height| {
                        if let Some(ui) = weak.upgrade() {
                            for window in std::iter::once(&ui.popup_window)
                                .chain(ui.other_stacks.borrow().iter().map(|(w, _)| w))
                            {
                                if window.monitor().as_ref() == Some(&output) {
                                    let scroll =
                                        window.child().and_downcast::<ScrolledWindow>().unwrap();
                                    scroll.set_max_content_height((height - 8).max(1));
                                }
                            }
                        }
                    });
                    w.set_child(Some(&surface));
                    for e in [Edge::Top, Edge::Right, Edge::Left, Edge::Bottom] {
                        w.set_anchor(e, true);
                    }
                    let click = gtk4::GestureClick::new();
                    click.set_button(0);
                    let weak = Rc::downgrade(self);
                    click.connect_pressed(move |_, _, _, _| {
                        if let Some(ui) = weak.upgrade() {
                            ui.collapse_stacks()
                        }
                    });
                    w.add_controller(click);
                    let key = EventControllerKey::new();
                    let weak = Rc::downgrade(self);
                    key.connect_key_pressed(move |_, k, _, _| {
                        if k == gdk::Key::Escape
                            && let Some(ui) = weak.upgrade()
                        {
                            ui.collapse_stacks();
                            return glib::Propagation::Stop;
                        }
                        glib::Propagation::Proceed
                    });
                    w.add_controller(key);
                    guards.push(w.clone());
                    w
                });
            guard.set_keyboard_mode(if owner.monitor().as_ref() == Some(&monitor) {
                KeyboardMode::Exclusive
            } else {
                KeyboardMode::None
            });
            guard.present();
            backdrop_input(&guard, true);
        }
    }

    pub fn upsert_notification(
        self: &Rc<Self>,
        param: NotificationParam,
        show_popup: bool,
        timeout_secs: Option<u32>,
    ) {
        let id = param.id;
        let cfg = self.config.borrow();

        if param.is_hardware_osd() {
            if self.control_center.history_cards.borrow().contains_key(&id) {
                self.remove_history_card(id);
            }
            if !show_popup {
                self.hide_popup(id);
                return;
            }
            if self.popup_cards.borrow().contains_key(&id) {
                self.hide_popup(id);
            }
            if let Some(old) = self.osd_id.replace(Some(id))
                && old != id
            {
                (self.on_action)(UiAction::Close {
                    id: old,
                    reason: super::model::REASON_EXPIRED,
                });
            }
            self.control_center.quick.place_feedback(&self.osd_window);
            let mut slot = self.osd_card.borrow_mut();
            if let Some(card) = slot.as_ref() {
                card.update(param, &cfg, &self.on_action);
            } else {
                let card = CardHandle::new(param, &cfg, false, self.on_action.clone());
                let content = self
                    .osd_motion
                    .first_child()
                    .and_downcast::<GtkBox>()
                    .unwrap();
                content.append(&card.take_surface_content());
                *slot = Some(card);
            }
            self.osd_motion.osd(&self.osd_window, true);
            self.popup_timer(id).reset(timeout_secs);
            self.trace_paint(&self.osd_window, id);
            return;
        }
        if self.osd_id.get() == Some(id) {
            self.hide_popup(id);
        }

        if param.transient {
            self.remove_history_card(id);
        } else {
            self.control_center.remember_anchor();
            // Update or prepend history card
            let existing = self.control_center.history_cards.borrow().get(&id).cloned();
            if let Some(card) = existing {
                card.update(param.clone(), &cfg, &self.on_action);
            } else {
                let card = CardHandle::new(param.clone(), &cfg, true, self.on_action.clone());
                self.control_center.history_list.prepend(&card.row);
                self.control_center
                    .history_cards
                    .borrow_mut()
                    .insert(id, card);
            }
            self.control_center.sync_placeholder();
        }

        if show_popup {
            let critical = param.urgency == super::model::Urgency::Critical;
            let existing = self.popup_cards.borrow().get(&id).cloned();
            let (window, stack) = if let Some((card, stack)) = existing {
                card.update(param, &cfg, &self.on_action);
                stack.priority(id, critical);
                (stack.root().and_downcast::<Window>().unwrap(), stack)
            } else {
                let (window, stack) = self.stack_for_output(&cfg);
                match stack.admit(critical, |old| {
                    self.popup_timers
                        .borrow()
                        .get(&old)
                        .is_some_and(|t| t.protected())
                }) {
                    super::toasts::Admission::Available => {}
                    super::toasts::Admission::Evict(old) => self.expire_visible(old),
                    super::toasts::Admission::HistoryOnly => {
                        self.expire_visible(id);
                        return;
                    }
                }
                let card = CardHandle::new(param, &cfg, false, self.on_action.clone());
                let content = card.take_surface_content();
                self.popup_timer(id).bind(&content, &window);
                let pinned = stack.ids().first().copied().filter(|front| {
                    self.popup_timers
                        .borrow()
                        .get(front)
                        .is_some_and(|t| t.interacting())
                });
                stack.show_card(id, content, critical, pinned);
                self.popup_cards
                    .borrow_mut()
                    .insert(id, (card, stack.clone()));
                (window, stack)
            };
            self.sync_stack(&stack);
            if !window.is_visible() {
                window.present();
            }
            self.trace_paint(&window, id);
            self.popup_timer(id).reset(timeout_secs);
        } else {
            self.hide_popup(id);
        }
    }

    fn trace_paint(&self, window: &Window, id: u32) {
        if super::trace::enabled() {
            super::trace::mark("notify_widgets_ready", id);
            if let Some(clock) = window.frame_clock() {
                let signal = Rc::new(RefCell::new(None));
                let disconnect = signal.clone();
                let handler = clock.connect_after_paint(move |clock| {
                    super::trace::mark("notify_after_paint", id);
                    if let Some(handler) = disconnect.borrow_mut().take() {
                        clock.disconnect(handler);
                    }
                });
                signal.replace(Some(handler));
                window.queue_draw();
            }
        }
    }

    fn popup_timer(&self, id: u32) -> Rc<Timer> {
        self.popup_timers
            .borrow_mut()
            .entry(id)
            .or_insert_with(|| {
                let cb = self.on_action.clone();
                Timer::new(move || {
                    cb(UiAction::Close {
                        id,
                        reason: super::model::REASON_EXPIRED,
                    })
                })
            })
            .clone()
    }

    pub fn hide_popup(self: &Rc<Self>, id: u32) {
        if let Some(timer) = self.popup_timers.borrow_mut().remove(&id) {
            timer.dismiss();
        }
        if self.osd_id.get() == Some(id) {
            super::trace::mark("osd_expired", id);
            self.osd_id.set(None);
            self.osd_motion.osd(&self.osd_window, false);
        }
        self.hide_toast(id);
    }

    fn hide_toast(self: &Rc<Self>, id: u32) {
        let old = self.popup_cards.borrow_mut().remove(&id);
        if let Some((_, stack)) = old {
            stack.dismiss(id);
            self.sync_stack(&stack);
        }
    }

    pub fn hide_all_popups(self: &Rc<Self>) {
        for (_, timer) in self.popup_timers.borrow_mut().drain() {
            timer.dismiss();
        }
        self.osd_id.set(None);
        self.osd_motion.osd(&self.osd_window, false);
        self.collapse_stacks();
        for (id, (_, stack)) in self.popup_cards.borrow_mut().drain() {
            stack.dismiss(id);
        }
    }

    pub fn remove_notification(self: &Rc<Self>, id: u32) {
        self.hide_popup(id);
        self.remove_history_card(id);
    }

    fn remove_history_card(&self, id: u32) {
        let removed = self.control_center.history_cards.borrow_mut().remove(&id);
        if let Some(card) = removed {
            self.control_center.anchor_before_removal(&card.row);
            self.control_center.history_list.remove(&card.row);
            self.control_center.sync_placeholder();
        }
    }

    pub fn clear_all(self: &Rc<Self>) {
        self.hide_all_popups();
        for (_, card) in self.control_center.history_cards.borrow_mut().drain() {
            self.control_center.history_list.remove(&card.row);
        }
        self.control_center.sync_placeholder();
    }
}

#[cfg(test)]
mod quick_settings_tests {
    use super::*;

    fn settle() {
        let context = glib::MainContext::default();
        let end = std::time::Instant::now() + Duration::from_millis(400);
        while std::time::Instant::now() < end {
            while context.pending() {
                context.iteration(false);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    #[ignore = "requires live PipeWire/PulseAudio; temporarily adds virtual audio devices"]
    fn gtk_audio_events_reconcile_hotplug_and_defaults() {
        fn pactl(args: &[&str]) -> String {
            let out = Command::new("pactl").args(args).output().unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        }
        struct Restore {
            sink: String,
            source: String,
            modules: Vec<String>,
        }
        impl Drop for Restore {
            fn drop(&mut self) {
                let _ = Command::new("pactl")
                    .args(["set-default-sink", &self.sink])
                    .status();
                let _ = Command::new("pactl")
                    .args(["set-default-source", &self.source])
                    .status();
                for module in self.modules.iter().rev() {
                    let _ = Command::new("pactl")
                        .args(["unload-module", module])
                        .status();
                }
            }
        }
        let mut restore = Restore {
            sink: pactl(&["get-default-sink"]),
            source: pactl(&["get-default-source"]),
            modules: Vec::new(),
        };
        gtk4::init().unwrap();
        let app = Application::builder()
            .application_id("org.arch.AudioEventTest")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gio::Cancellable::NONE).unwrap();
        let cc = ControlCenterWidgets::new(&app, &NotifyConfig::default(), Rc::new(|_| {}));
        cc.watch_audio();
        settle();
        let output = &cc.quick.output.list;
        let input = &cc.quick.input.list;
        let output_row = output.first_child().unwrap();
        let input_row = input.first_child().unwrap();
        let count = |list: &gtk4::ListBox| {
            let mut n = 0;
            let mut row = list.first_child();
            while let Some(r) = row {
                n += 1;
                row = r.next_sibling();
            }
            n
        };
        let before = (count(output), count(input));
        let monitor = gdk::Display::default()
            .unwrap()
            .monitors()
            .item(0)
            .unwrap()
            .downcast::<gdk::Monitor>()
            .unwrap();
        cc.quick.toggle(&monitor.connector().unwrap(), 44, 50);
        settle();
        cc.quick.output.button.set_active(true);
        assert!(cc.quick.output.menu.is_visible());
        restore.modules.push(pactl(&[
            "load-module",
            "module-null-sink",
            "sink_name=arch_popup_latency_test",
            "sink_properties=device.description=PopupLatencyOutput",
        ]));
        restore.modules.push(pactl(&[
            "load-module",
            "module-remap-source",
            &format!("master={}", restore.source),
            "source_name=arch_popup_latency_input",
            "source_properties=device.description=PopupLatencyInput",
        ]));
        settle();
        settle();
        assert_eq!((count(output), count(input)), (before.0 + 1, before.1 + 1));
        assert_eq!(output.first_child().as_ref(), Some(&output_row));
        assert_eq!(input.first_child().as_ref(), Some(&input_row));
        let label = |button: &gtk4::ToggleButton| {
            button
                .child()
                .unwrap()
                .first_child()
                .unwrap()
                .next_sibling()
                .unwrap()
                .downcast::<Label>()
                .unwrap()
                .text()
                .to_string()
        };
        assert!(
            cc.quick.output.menu.is_visible(),
            "hotplug must not close the selector"
        );
        cc.quick.input.button.set_active(true);
        for _ in 0..3 {
            pactl(&["set-default-sink", "arch_popup_latency_test"]);
            pactl(&["set-default-source", "arch_popup_latency_input"]);
            settle();
            assert_eq!(label(&cc.quick.output.button), "PopupLatencyOutput");
            assert_eq!(label(&cc.quick.input.button), "PopupLatencyInput");
            assert_eq!(output.first_child().as_ref(), Some(&output_row));
            assert_eq!(input.first_child().as_ref(), Some(&input_row));
            pactl(&["set-default-sink", &restore.sink]);
            pactl(&["set-default-source", &restore.source]);
            settle();
        }
        drop(restore);
        settle();
        settle();
        assert_eq!((count(output), count(input)), before);
        assert_eq!(output.first_child().as_ref(), Some(&output_row));
        assert_eq!(input.first_child().as_ref(), Some(&input_row));
        cc.quick.close();
        cc.quick.window.close();
        let subscription = cc.audio_events.borrow().as_ref().unwrap().clone();
        cc.stop_audio();
        subscription.wait(gio::Cancellable::NONE).unwrap();
        assert!(
            subscription.has_signaled(),
            "subscription must terminate with its UI owner"
        );
    }

    #[test]
    #[ignore = "requires a live Hyprland GTK session and audio server"]
    fn gtk_quick_settings_geometry_menus_and_dismissal() {
        gtk4::init().unwrap();
        let app = Application::builder()
            .application_id("org.arch.QuickSettingsTest")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gio::Cancellable::NONE).unwrap();
        let provider = CssProvider::new();
        let errors = Rc::new(RefCell::new(Vec::new()));
        let collected = errors.clone();
        provider.connect_parsing_error(move |_, _, error| {
            collected.borrow_mut().push(error.to_string())
        });
        provider.load_from_path(crate::common::repo().join(".config/arch/notifications/style.css"));
        let display = gdk::Display::default().unwrap();
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_USER,
        );
        assert!(
            errors.borrow().is_empty(),
            "CSS errors: {:?}",
            errors.borrow()
        );
        crate::icons::setup(&display);
        let cc = ControlCenterWidgets::new(&app, &NotifyConfig::default(), Rc::new(|_| {}));
        let monitor = display
            .monitors()
            .item(0)
            .unwrap()
            .downcast::<gdk::Monitor>()
            .unwrap();
        let connector = monitor.connector().unwrap();
        // Let the asynchronous hardware probes populate the retained rows
        // before measuring page changes during the first presentation.
        settle();
        cc.quick.toggle(&connector, 44, 50);
        cc.refresh_hardware();
        settle();
        let quick = &cc.quick;
        assert_eq!(quick.window.width(), 700);
        assert_eq!(
            quick.window.margin(Edge::Top)
                + quick
                    .window
                    .child()
                    .and_downcast::<MotionBin>()
                    .unwrap()
                    .card_bounds(&quick.window)
                    .unwrap()
                    .y()
                    .round() as i32,
            44
        );
        assert_eq!(quick.window.monitor().as_ref(), Some(&monitor));
        let height = quick.window.height();
        let width = quick.window.width();
        quick
            .sounds
            .section
            .last_child()
            .unwrap()
            .last_child()
            .and_downcast::<Button>()
            .unwrap()
            .emit_clicked();
        settle();
        assert_eq!(
            (quick.window.width(), quick.window.height()),
            (width, height)
        );
        assert!(quick.sounds.back());
        settle();
        assert_eq!(
            (quick.window.width(), quick.window.height()),
            (width, height)
        );
        let audio = quick.content.parent().unwrap().parent().unwrap();
        let display_column = quick.backlights.parent().unwrap().parent().unwrap();
        let columns = audio.parent().unwrap();
        let root = columns.parent().unwrap().parent().unwrap();
        assert!(root.has_css_class("quick-settings"));
        let bounds = |widget: &gtk4::Widget| widget.compute_bounds(&root).unwrap();
        assert_eq!(bounds(&audio).width(), 350.);
        assert_eq!(bounds(&display_column).width(), 350.);
        assert_eq!(bounds(&audio).y(), bounds(&display_column).y());
        assert_eq!(bounds(&display_column).x(), 350.);
        let mut edge = 0.;
        let mut center = None;
        let mut dividers = Vec::new();
        let mut child = root.first_child();
        while let Some(widget) = child {
            child = widget.next_sibling();
            let line = if widget.is::<Separator>() {
                let line = bounds(&widget);
                assert_eq!((line.x(), line.width(), line.height()), (0., 700., 1.));
                line
            } else {
                let divider = widget.last_child().and_downcast::<Separator>().unwrap();
                let line = bounds(divider.upcast_ref());
                assert_eq!(line.width(), 1.);
                assert_eq!(line.x(), *center.get_or_insert(line.x()));
                assert!((line.x() - 350.).abs() <= 1.);
                dividers.push(divider);
                line
            };
            assert_eq!(line.y(), edge);
            edge += line.height();
        }
        assert_eq!(edge, root.height() as f32);
        let sliders = root.last_child().unwrap().first_child().unwrap();
        let strength = sliders.first_child().unwrap();
        let opacity = sliders.last_child().unwrap();
        assert_eq!(bounds(&strength).width(), 350.);
        assert_eq!(bounds(&opacity).x(), 350.);
        let slider_width = cc.volume.scale.widget.width();
        assert_eq!(cc.backlight.scale.widget.width(), slider_width);
        quick.fit_width(715, Some(50));
        settle();
        assert_eq!(quick.window.width(), 350);
        assert!(dividers.iter().all(|line| !line.is_visible()));
        assert!(bounds(&audio).y() < bounds(&display_column).y());
        assert!(bounds(&strength).y() < bounds(&opacity).y());
        assert_eq!(cc.volume.scale.widget.width(), slider_width);
        assert_eq!(cc.backlight.scale.widget.width(), slider_width);
        quick.fit_width(320, None);
        settle();
        assert!(quick.window.width() <= 304);
        assert_eq!(cc.volume.scale.widget.width(), slider_width);
        quick.fit_width(716, Some(50));
        settle();
        assert_eq!(quick.window.margin(Edge::Left), 8);
        assert_eq!(quick.window.width(), width);
        assert_eq!(quick.window.height(), height);
        quick.fit_width(monitor.geometry().width(), Some(50));
        settle();
        assert_eq!(
            quick
                .output
                .button
                .compute_bounds(&quick.content)
                .unwrap()
                .height(),
            26.0
        );
        let control_row = cc
            .volume
            .root
            .first_child()
            .unwrap()
            .next_sibling()
            .unwrap();
        // compute_bounds measures the rendered border box, including CSS padding.
        let anchor_width = quick
            .output
            .button
            .compute_bounds(&quick.content)
            .unwrap()
            .width();
        assert_eq!(
            anchor_width,
            control_row.compute_bounds(&quick.content).unwrap().width()
        );
        assert_eq!(cc.volume.scale.upper(), 150.0);
        assert_eq!(cc.mic.scale.upper(), 100.0);
        quick.output.button.set_active(true);
        settle();
        assert_eq!(
            (quick.window.width(), quick.window.height()),
            (width, height)
        );
        let popover = &quick.output.menu;
        assert!(popover.is_visible());
        let menu_width = popover.compute_bounds(&quick.window).unwrap().width() as i32;
        assert_eq!(
            menu_width, anchor_width as i32,
            "floating menu must match anchor border box"
        );
        quick.input.button.set_active(true);
        settle();
        assert!(!popover.is_visible());
        let input_menu = &quick.input.menu;
        assert!(input_menu.is_visible());
        assert_eq!(
            (quick.window.width(), quick.window.height()),
            (width, height)
        );
        cc.quick.toggle(&connector, 44, 50);
        assert!(!quick.is_open());
        assert!(!input_menu.opened());
        quick.toggle(&connector, monitor.geometry().height() - height - 5, 50);
        settle();
        // A long device list requires opening above this near-bottom anchor.
        for _ in 0..20 {
            quick
                .input
                .list
                .append(&Label::new(Some("Additional audio device")));
        }
        quick.input.button.set_active(true);
        settle();
        let bounds = input_menu.compute_bounds(&quick.window).unwrap();
        let anchor = quick.input.button.compute_bounds(&quick.window).unwrap();
        assert!(bounds.y() + bounds.height() <= anchor.y());
        let controllers = quick.window.observe_controllers();
        for index in 0..controllers.n_items() {
            if let Ok(keys) = controllers
                .item(index)
                .unwrap()
                .downcast::<EventControllerKey>()
            {
                if keys.name().as_deref() != Some("quick-settings-keys") {
                    continue;
                }
                keys.emit_by_name::<bool>(
                    "key-pressed",
                    &[&gdk::Key::Escape, &0u32, &gdk::ModifierType::empty()],
                );
                assert!(!input_menu.opened());
                assert!(quick.window.is_visible());
                keys.emit_by_name::<bool>(
                    "key-pressed",
                    &[&gdk::Key::Escape, &0u32, &gdk::ModifierType::empty()],
                );
                assert!(!quick.is_open());
            }
        }
        // Simulate a shorter logical work area without changing display scale.
        let available = height - 100;
        quick.toggle(&connector, monitor.geometry().height() - available, 50);
        settle();
        let scroll = root
            .ancestor(gtk4::ScrolledWindow::static_type())
            .and_downcast::<gtk4::ScrolledWindow>()
            .unwrap();
        let adjustment = scroll.vadjustment();
        assert!(quick.window.height() <= available);
        assert!(adjustment.upper() > adjustment.page_size());
        adjustment.set_value(adjustment.upper());
        settle();
        assert!(adjustment.value() > 0.);
        quick.close();
        quick.window.close();
        cc.window.close();
        gtk4::style_context_remove_provider_for_display(&display, &provider);
    }
}

#[cfg(test)]
mod notification_renderer_tests {
    use super::*;
    use glib::variant::ToVariant;

    fn notification(tag: &str) -> NotificationParam {
        let hints = VariantDict::new(None);
        hints.insert("x-canonical-private-synchronous", tag);
        hints.insert("value", 55i32);
        let args = glib::Variant::tuple_from_iter([
            "arch".to_variant(),
            0u32.to_variant(),
            "".to_variant(),
            "Brightness".to_variant(),
            "".to_variant(),
            Vec::<String>::new().to_variant(),
            hints.end(),
            (-1i32).to_variant(),
        ]);
        NotificationParam::from_dbus_args(&args).unwrap()
    }

    #[test]
    fn notification_line_breaks_become_spaces() {
        assert_eq!(
            single_line("a\r\nb\rc\nd\u{85}e\u{2028}f\u{2029}g"),
            "a b c d e f g"
        );
    }

    #[test]
    #[ignore = "requires GTK and a Wayland layer-shell compositor"]
    fn toast_layers_bound_bursts_and_keep_independent_history() {
        gtk4::init().unwrap();
        let app = Application::builder()
            .application_id("org.arch.StackTest")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gio::Cancellable::NONE).unwrap();
        let actions = Rc::new(RefCell::new(Vec::new()));
        let log = actions.clone();
        let ui = NotifyUi::new(
            &app,
            NotifyConfig::default(),
            Rc::new(move |a| log.borrow_mut().push(a)),
        );
        let settle = || {
            glib::MainContext::default().block_on(glib::timeout_future(Duration::from_millis(550)))
        };
        let add = |id, critical| {
            let mut p = notification("regular");
            p.id = id;
            if critical {
                p.urgency = super::super::model::Urgency::Critical;
            }
            ui.upsert_notification(p, true, (!critical).then_some(3));
            assert!(ui.stack.observe_children().n_items() <= 3);
        };
        add(1, true);
        add(2, false);
        add(3, false);
        settle();
        let stack = &ui.stack;
        let card = |id| ui.popup_cards.borrow()[&id].0.clone();
        assert_eq!(stack.ids(), [3, 2, 1]);
        assert_eq!(card(3).indicator.get(), Some((2, false)));
        assert!(!card(2).notification_box.parent().unwrap().can_target());
        let timer = ui.popup_timers.borrow().len();
        add(4, false);
        assert_eq!(stack.ids(), [4, 3, 1]);
        let current = card(4);
        add(4, false);
        assert!(Rc::ptr_eq(&current, &card(4)));
        assert_eq!(ui.control_center.history_cards.borrow().len(), 4);
        let toggle = || {
            let id = stack.ids()[0];
            card(id)
                .actions_box
                .first_child()
                .and_downcast::<Button>()
                .unwrap()
                .emit_clicked()
        };
        toggle();
        add(5, false);
        for _ in 0..6 {
            settle();
        }
        assert!(
            !actions
                .borrow()
                .iter()
                .any(|a| matches!(a, UiAction::Close { id: 3 | 4, .. }))
        );
        assert_eq!(stack.ids(), [4, 3, 1]);
        ui.hide_popup(3);
        assert!(stack.expanded());
        add(5, false);
        assert!(stack.expanded());
        settle();
        assert!(card(4).notification_box.parent().unwrap().can_target());
        card(5)
            .actions_box
            .last_child()
            .and_downcast::<Button>()
            .unwrap()
            .emit_clicked();
        assert!(matches!(
            actions.borrow().last(),
            Some(UiAction::Body { id: 5 })
        ));
        assert!(stack.expanded());
        toggle();
        add(6, false);
        assert!(!stack.expanded());
        ui.hide_popup(6);
        add(7, false);
        for i in 8..=100 {
            add(i, false);
        }
        assert_eq!(stack.ids(), [100, 99, 1]);
        assert_eq!(ui.popup_timers.borrow().len(), timer);
        ui.hide_popup(99);
        assert_eq!(card(100).indicator.get(), Some((1, false)));
        ui.hide_popup(100);
        assert_eq!(stack.ids(), [1]);
        assert_eq!(card(1).indicator.get(), None);
        assert_eq!(ui.control_center.history_cards.borrow().len(), 100);
        settle();
        assert_eq!(stack.observe_children().n_items(), 1);
        ui.hide_all_popups();
        settle();
    }

    #[test]
    #[ignore = "requires GTK and a Wayland layer-shell compositor"]
    fn toast_menu_keeps_card_alive_after_pointer_leaves() {
        gtk4::init().unwrap();
        let app = Application::builder()
            .application_id("org.arch.ToastMenuTest")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gio::Cancellable::NONE).unwrap();
        let expired = Rc::new(Cell::new(false));
        let log = expired.clone();
        let ui = NotifyUi::new(
            &app,
            NotifyConfig::default(),
            Rc::new(move |action| {
                if matches!(action, UiAction::Close { id: 77, .. }) {
                    log.set(true);
                }
            }),
        );
        let wait = |ms| {
            glib::MainContext::default().block_on(glib::timeout_future(Duration::from_millis(ms)))
        };
        let mut p = notification("regular");
        p.id = 77;
        ui.upsert_notification(p, true, Some(1));
        let timer = ui.popup_timer(77);
        timer.set(Pause::Pointer, true);
        wait(350);
        let menu = gtk4::Popover::new();
        menu.set_autohide(false);
        menu.set_child(Some(&Label::new(Some("Action"))));
        menu.set_parent(&ui.popup_cards.borrow()[&77].0.summary);
        menu.popup();
        wait(200);
        assert!(menu.is_mapped());
        timer.set(Pause::Pointer, false);
        assert!(timer.interacting());
        wait(1150);
        assert!(!expired.get());
        menu.popdown();
        wait(300);
        menu.unparent();
        assert!(!timer.interacting());
        wait(1100);
        assert!(expired.get());
        ui.hide_all_popups();
    }

    #[test]
    #[ignore = "requires GTK and a Wayland layer-shell compositor"]
    fn toast_reversal_keeps_allocated_rows_until_hidden() {
        gtk4::init().unwrap();
        let app = Application::builder()
            .application_id("org.arch.ToastMotionTest")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gio::Cancellable::NONE).unwrap();
        let ui = NotifyUi::new(&app, NotifyConfig::default(), Rc::new(|_| {}));
        let mut param = notification("regular");
        param.transient = true;
        let settle = || {
            glib::MainContext::default().block_on(glib::timeout_future(Duration::from_millis(300)))
        };
        ui.upsert_notification(param.clone(), true, None);
        settle();
        let size = || (ui.popup_window.width(), ui.popup_window.height());
        let before = size();
        assert!(before.0 > 0 && before.1 > 0);
        ui.hide_popup(param.id);
        if motion_enabled(&ui.stack) {
            assert!(!ui.stack.first_child().unwrap().can_target());
            assert_eq!(size(), before);
        } else {
            assert!(ui.stack.first_child().is_none());
            assert!(!ui.popup_window.is_visible());
        }
        ui.upsert_notification(param.clone(), true, None);
        ui.upsert_notification(param, true, None);
        settle();
        assert!(ui.popup_window.is_visible());
        assert_eq!(ui.popup_window.keyboard_mode(), KeyboardMode::None);
        assert_eq!(ui.stack.first_child().unwrap().opacity(), 1.);
        assert_eq!(size(), before);
        assert!(ui.stack.first_child().unwrap().next_sibling().is_none());
        let mut next = notification("another");
        next.id = 42;
        next.transient = true;
        ui.upsert_notification(next.clone(), true, None);
        settle();
        assert!(size().1 > before.1);
        ui.hide_popup(next.id);
        glib::MainContext::default().block_on(glib::timeout_future(Duration::from_millis(45)));
        next.id = 43;
        ui.upsert_notification(next, true, None);
        settle();
        assert_eq!(ui.popup_cards.borrow().len(), 2);
        assert_eq!(ui.stack.observe_children().n_items(), 2);
        ui.hide_popup(43);
        settle();
        assert_eq!(size(), before);
        ui.hide_all_popups();
        settle();
        assert!(!ui.popup_window.is_visible());
        assert!(ui.stack.first_child().is_none());
    }

    #[test]
    #[ignore = "requires a graphical GTK session"]
    fn popup_and_center_ellipsize_without_resizing() {
        gtk4::init().unwrap();
        let config = NotifyConfig::default();
        let action: ActionCallback = Rc::new(|_| {});
        for center in [false, true] {
            let mut param = notification("download");
            param.body = "Short".into();
            let card = CardHandle::new(param.clone(), &config, center, action.clone());
            let width = if center {
                config.control_center_width
            } else {
                config.notification_window_width
            };
            let size = || {
                (
                    card.row.measure(Orientation::Horizontal, -1).1,
                    card.row.measure(Orientation::Vertical, width).1,
                )
            };
            let before = size();
            param.summary = "Title\r\ntext".repeat(100);
            param.body = "<b>Body\ntext&#10;more&#x2028;words</b>".repeat(100);
            card.update(param.clone(), &config, &action);
            assert_eq!(card.body.text(), "Body text more words".repeat(100));
            assert_eq!(size(), before);
            card.row.allocate(width, before.1, -1, None);
            for label in [&card.summary, &card.body] {
                assert!(!label.text().contains(['\r', '\n']));
                assert_eq!(label.layout().line_count(), 1);
                assert!(label.layout().is_ellipsized());
            }
            assert_eq!(card.current_param.borrow().summary, param.summary);
            assert_eq!(card.current_param.borrow().body, param.body);
        }
    }

    #[test]
    #[ignore = "requires a graphical GTK session"]
    fn brightness_and_volume_notifications_share_segmented_renderer() {
        gtk4::init().unwrap();
        let config = NotifyConfig::default();
        let action: ActionCallback = Rc::new(|_| {});
        let card = CardHandle::new(notification("volume_notif"), &config, false, action.clone());
        for tag in [
            "volume_notif",
            "microphone_notif",
            "brightness_notif",
            "keyboard_brightness_notif",
            "screen_brightness",
            "keyboard_brightness",
        ] {
            card.update(notification(tag), &config, &action);
            assert!(
                card.segmented.widget.is_visible(),
                "{tag} must use the shared segmented control"
            );
            assert!(
                !card.progress_bar.is_visible(),
                "{tag} must hide the solid progress bar"
            );
            assert!(card.notification_box.has_css_class("hardware-osd"));
            assert_eq!(card.segmented.value(), 55.0);
            assert_eq!(card.percentage.text(), "55%");
            assert!(!card.footer_scroll.is_visible() && !card.divider.is_visible());
            assert!(!card.summary.is_visible() && !card.body.is_visible());
            if matches!(tag, "volume_notif" | "microphone_notif") {
                let mut param = notification(tag);
                let normal = card.img.icon_name().unwrap();
                param.muted = true;
                card.update(param.clone(), &config, &action);
                let muted = if tag == "volume_notif" {
                    "volume-x"
                } else {
                    "mic-off"
                };
                assert_eq!(card.img.icon_name().unwrap(), crate::icons::symbolic(muted));
                param.muted = false;
                card.update(param, &config, &action);
                assert_eq!(card.img.icon_name().unwrap(), normal);
            }
            assert_eq!(
                card.segmented.upper(),
                if tag == "volume_notif" { 150.0 } else { 100.0 }
            );
        }
        card.update(notification("download_progress"), &config, &action);
        assert!(!card.segmented.widget.is_visible());
        assert!(card.progress_bar.is_visible());
    }
}

#[cfg(test)]
pub(super) fn test_click_routing(cfg: &NotifyConfig) {
    use gio::glib::variant::ToVariant;
    for history in [false, true] {
        let args = (
            "Routing",
            70u32,
            "",
            "Title",
            "Body",
            vec!["custom", "Action", "open-app", "Open", "reply", "Reply"],
            std::collections::HashMap::<String, glib::Variant>::new(),
            -1i32,
        )
            .to_variant();
        let param = NotificationParam::from_dbus_args(&args).unwrap();
        let actions = Rc::new(RefCell::new(Vec::new()));
        let recorded = actions.clone();
        let card = CardHandle::new(
            param,
            cfg,
            history,
            Rc::new(move |a| recorded.borrow_mut().push(a)),
        );
        let overlay = card
            .notification_box
            .first_child()
            .unwrap()
            .downcast::<gtk4::Overlay>()
            .unwrap();
        let body = overlay.child().unwrap();
        let controllers = body.observe_controllers();
        for index in 0..controllers.n_items() {
            if let Ok(gesture) = controllers
                .item(index)
                .unwrap()
                .downcast::<gtk4::GestureClick>()
            {
                gesture.emit_by_name::<()>("released", &[&1i32, &2f64, &2f64]);
                gesture.emit_by_name::<()>("released", &[&2i32, &2f64, &2f64]);
            }
        }
        assert_eq!(actions.borrow().len(), 1);
        assert!(matches!(actions.borrow()[0], UiAction::Body { id: 70 }));
        let mut widget = card.actions_box.first_child();
        while let Some(child) = widget {
            widget = child.next_sibling();
            if let Ok(button) = child.downcast::<Button>() {
                match button.tooltip_text().as_deref() {
                    Some("Open Application") => {
                        let icon = button.child().unwrap().downcast::<Image>().unwrap();
                        assert_eq!(icon.pixel_size(), 16);
                        let paintable = icon
                            .paintable()
                            .unwrap()
                            .downcast::<gtk4::IconPaintable>()
                            .unwrap();
                        assert!(paintable.is_symbolic());
                        assert!(
                            paintable
                                .file()
                                .unwrap()
                                .path()
                                .unwrap()
                                .ends_with("lucide-arrow-up-right-symbolic.svg")
                        );
                    }
                    Some("Reply") => assert_eq!(button.label().as_deref(), Some("Reply")),
                    Some("Action") => {}
                    other => panic!("Unexpected action tooltip: {other:?}"),
                }
                button.emit_clicked();
            }
        }
        assert_eq!(actions.borrow().len(), 4);
        assert!(
            matches!(&actions.borrow()[2],UiAction::Invoke{id:70,action} if action=="open-app")
        );
        assert!(matches!(&actions.borrow()[3],UiAction::Invoke{id:70,action} if action=="reply"));
        assert!(matches!(&actions.borrow()[1],UiAction::Invoke{id:70,action} if action=="custom"));
        let mut widget = overlay.first_child();
        while let Some(child) = widget {
            widget = child.next_sibling();
            if let Ok(button) = child.downcast::<Button>() {
                button.emit_clicked();
            }
        }
        assert_eq!(actions.borrow().len(), 5);
        assert!(matches!(
            actions.borrow()[4],
            UiAction::Close { id: 70, .. }
        ));
    }
}
