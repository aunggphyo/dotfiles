//! GTK4 layer-shell popup stack, shared card widget, and Control Center UI.
use super::model::{
    NotificationParam, NotifyConfig, PositionX, PositionY, RawImageData, SurfaceLayer, css_path,
    recognized_action_icon, safe_pango_markup,
};
use crate::{brightness, bus};
use gio::glib::{self, ControlFlow, SourceId, VariantDict};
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

const BASE_CSS: &str = r#"
:root {
  --notification-icon-size: 20px;
  --notification-app-icon-size: calc(var(--notification-icon-size) / 3);
}
.notification .image { -gtk-icon-size: var(--notification-icon-size); }
.notification .app-icon { -gtk-icon-size: var(--notification-app-icon-size); }
window.arch-notify-backdrop { background: transparent; border: none; box-shadow: none; }
window.arch-notify-surface {
  background: transparent;
}
.floating-notifications,
.control-center-list {
  background: transparent;
}
.notification-row {
  background: transparent;
  padding: 0;
  margin: 0;
}
.notification-background {
  min-width: 340px;
}
.notification-alt-actions {
  margin: 0;
}
.body-image {
  margin-top: 4px;
  border-radius: 6px;
}
"#;

#[derive(Clone)]
pub enum UiAction {
    Close { id: u32, reason: u32 },
    Invoke { id: u32, action: String },
    ToggleDnd(bool),
    ClearAll,
    SetPanelOpen(bool),
}

type ActionCallback = Rc<dyn Fn(UiAction)>;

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
    percentage: Label,
    body_image: Picture,
    divider: Separator,
    footer_scroll: ScrolledWindow,
    actions_box: GtkBox,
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
        clamp.set_halign(Align::Center);
        clamp.set_width_request(cfg.notification_window_width);
        clamp.add_css_class("notification-background");

        let overlay = gtk4::Overlay::new();
        clamp.append(&overlay);

        let notification_box = GtkBox::new(Orientation::Vertical, 0);
        notification_box.set_overflow(Overflow::Hidden);
        notification_box.add_css_class("notification");
        overlay.set_child(Some(&notification_box));

        let default_action = GtkBox::new(Orientation::Vertical, 0);
        default_action.add_css_class("notification-default-action");
        notification_box.append(&default_action);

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

        let _ = in_control_center;
        let summary = Label::new(None);
        summary.set_xalign(0.0);
        summary.set_hexpand(true);
        summary.set_max_width_chars(1);
        summary.set_wrap(true);
        summary.set_wrap_mode(pango::WrapMode::WordChar);
        summary.set_ellipsize(pango::EllipsizeMode::End);
        summary.set_lines(4);
        summary.add_css_class("summary");
        text_box.append(&summary);

        let body = Label::new(None);
        body.set_xalign(0.0);
        body.set_hexpand(true);
        body.set_max_width_chars(1);
        body.set_wrap(true);
        body.set_wrap_mode(pango::WrapMode::WordChar);
        body.set_natural_wrap_mode(gtk4::NaturalWrapMode::Word);
        body.set_ellipsize(pango::EllipsizeMode::End);
        body.set_lines(6);
        body.add_css_class("body");
        text_box.append(&body);

        let progress_row = GtkBox::new(Orientation::Horizontal, 8);
        text_box.append(&progress_row);

        let progress_bar = ProgressBar::new();
        progress_bar.set_hexpand(true);
        progress_bar.set_valign(Align::Center);
        progress_bar.add_css_class("card-track");
        progress_row.append(&progress_bar);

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
        actions_box.set_halign(Align::End);
        actions_box.add_css_class("notification-alt-actions");
        footer_scroll.set_child(Some(&actions_box));

        let close_button = Button::from_icon_name("window-close-symbolic");
        close_button.set_halign(Align::End);
        close_button.set_valign(Align::Start);
        close_button.set_tooltip_text(Some("Dismiss"));
        close_button.update_property(&[accessible::Property::Label("Dismiss")]);
        close_button.add_css_class("close-button");
        overlay.add_overlay(&close_button);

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
            percentage,
            body_image,
            divider,
            footer_scroll,
            actions_box,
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
        let cb_default = on_action.clone();
        let card_for_click = Rc::downgrade(&card);
        click.connect_released(move |_, _, _, _| {
            if let Some(card) = card_for_click.upgrade() {
                let p = card.current_param.borrow();
                if p.has_default_action {
                    cb_default(UiAction::Invoke {
                        id: p.id,
                        action: "default".into(),
                    });
                }
            }
        });
        default_action.add_controller(click);

        card.update(param, cfg, &on_action);
        card
    }

    fn update(&self, param: NotificationParam, cfg: &NotifyConfig, on_action: &ActionCallback) {
        *self.current_param.borrow_mut() = param.clone();

        for class in ["low", "normal", "critical"] {
            self.notification_box.remove_css_class(class);
        }
        self.notification_box
            .add_css_class(param.urgency.css_class());

        for class in ["success", "warning", "error"] {
            self.icon_container.remove_css_class(class);
        }
        if let Some(sem) = param.semantic_class() {
            self.icon_container.add_css_class(sem);
        }

        self.summary.set_text(&param.summary);
        self.summary.set_visible(!param.summary.is_empty());

        if let Some(body_text) = param.visible_body() {
            let markup = safe_pango_markup(body_text);
            self.body.set_markup(&markup);
            self.body.set_visible(true);
        } else {
            self.body.set_text("");
            self.body.set_visible(false);
        }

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
        self.update_actions(&param, on_action);
    }

    fn update_icons(&self, param: &NotificationParam, cfg: &NotifyConfig) {
        self.icon_container.set_visible(cfg.image_always_visible);
        if !cfg.image_always_visible {
            return;
        }
        self.img.clear();
        self.img_app_icon.clear();
        self.img_app_icon.set_visible(false);

        let fallback = param.fallback_icon();
        self.img.set_icon_name(Some(fallback));
        self.img.set_visible(true);

        let mut has_art = false;
        if let Some(raw) = &param.image_data {
            if let Some(tex) = texture_from_raw(raw, 20) {
                self.img.set_paintable(Some(&tex));
                has_art = true;
            }
        } else if let Some(path) = &param.image_path
            && apply_named_or_file_icon(&self.img, path)
        {
            has_art = true;
        }

        let target = if has_art {
            &self.img_app_icon
        } else {
            &self.img
        };
        let mut found = apply_named_or_file_icon(target, &param.app_icon);
        if !found && !param.desktop_entry.is_empty() {
            let id = format!(
                "{}.desktop",
                param.desktop_entry.trim_end_matches(".desktop")
            );
            if let Some(icon) = gio::DesktopAppInfo::new(&id).and_then(|app| app.icon()) {
                target.set_from_gicon(&icon);
                found = true;
            } else {
                found = apply_named_or_file_icon(target, &param.desktop_entry);
            }
        }
        if !found {
            found = apply_named_or_file_icon(target, &param.app_name.trim().to_ascii_lowercase());
        }
        self.img_app_icon.set_visible(has_art && found);
    }

    fn update_inline_image(&self, src: Option<&str>, cfg: &NotifyConfig) {
        let Some(src) = src else {
            self.body_image
                .set_paintable(Option::<&gdk::Paintable>::None);
            self.body_image.set_visible(false);
            return;
        };
        let path = src.strip_prefix("file://").unwrap_or(src).to_owned();
        if !Path::new(&path).is_file() {
            self.body_image.set_visible(false);
            return;
        }
        let max_w = cfg.body_image_width;
        let max_h = cfg.body_image_height;
        let pic = self.body_image.clone();
        glib::spawn_future_local(async move {
            let loaded = gio::spawn_blocking(move || load_scaled_raw(&path, max_w, max_h))
                .await
                .ok()
                .flatten();
            if let Some(raw) = loaded {
                let (w, h) = (raw.width, raw.height);
                if let Some(tex) = texture_from_raw(&raw, w.max(h)) {
                    pic.set_paintable(Some(&tex));
                    pic.set_size_request(w.min(max_w), h.min(max_h));
                    pic.set_visible(true);
                }
            }
        });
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
        let display = self.actions_box.display();
        let theme = IconTheme::for_display(&display);
        let id = param.id;
        for action in &param.actions {
            let icon_name = recognized_action_icon(&action.label).or_else(|| {
                (param.action_icons && theme.has_icon(&action.id)).then_some(action.id.as_str())
            });
            let btn = match icon_name {
                Some(icon) if theme.has_icon(icon) => Button::from_icon_name(icon),
                _ => Button::with_label(&action.label),
            };
            btn.add_css_class("card-action");
            btn.set_tooltip_text(Some(&action.label));
            btn.update_property(&[accessible::Property::Label(&action.label)]);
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

fn load_scaled_raw(path: &str, max_w: i32, max_h: i32) -> Option<RawImageData> {
    let pb = gdk_pixbuf::Pixbuf::from_file_at_scale(path, max_w, max_h, true).ok()?;
    Some(RawImageData {
        width: pb.width(),
        height: pb.height(),
        rowstride: pb.rowstride(),
        has_alpha: pb.has_alpha(),
        bits_per_sample: pb.bits_per_sample(),
        data: pb.read_pixel_bytes().to_vec(),
    })
}

fn texture_from_raw(raw: &RawImageData, size: i32) -> Option<gdk::Texture> {
    let bytes = glib::Bytes::from(&raw.data);
    let pb = gdk_pixbuf::Pixbuf::from_bytes(
        &bytes,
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

fn apply_named_or_file_icon(target: &Image, name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    if Path::new(name).is_absolute() || name.starts_with("file://") {
        let file = gio::File::for_commandline_arg(name);
        if file.path().is_some_and(|path| path.is_file()) {
            target.set_from_gicon(&gio::FileIcon::new(&file));
            return true;
        }
        return false;
    }
    let theme = IconTheme::for_display(&target.display());
    if theme.has_icon(name) {
        target.set_icon_name(Some(name));
        target.set_visible(true);
        return true;
    }
    false
}

struct MprisState {
    bus_name: String,
    status: String,
    position_us: i64,
    length_us: i64,
}

struct ControlCenterWidgets {
    window: Window,
    dnd_switch: Switch,
    dnd_updating: Rc<Cell<bool>>,
    mpris_root: GtkBox,
    mpris_art: Image,
    mpris_title: Label,
    mpris_subtitle: Label,
    mpris_progress: ProgressBar,
    mpris_elapsed: Label,
    mpris_duration: Label,
    mpris_play_btn: Button,
    mpris_timeline: GtkBox,
    mpris_state: Rc<RefCell<Option<MprisState>>>,
    volume_scale: Scale,
    volume_updating: Rc<Cell<bool>>,
    mic_scale: Scale,
    mic_updating: Rc<Cell<bool>>,
    backlight_row: GtkBox,
    backlight_scale: Scale,
    backlight_updating: Rc<Cell<bool>>,
    history_list: ListBox,
    history_scroll: ScrolledWindow,
    placeholder: GtkBox,
    history_cards: RefCell<HashMap<u32, Rc<CardHandle>>>,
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
        window.set_namespace(Some("swaync-control-center"));
        window.set_layer(match cfg.control_center_layer {
            SurfaceLayer::Overlay => Layer::Overlay,
            SurfaceLayer::Top => Layer::Top,
        });
        window.set_anchor(Edge::Top, true);
        window.set_margin(Edge::Top, cfg.control_center_margin_top);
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

        let outer_scroll = ScrolledWindow::new();
        outer_scroll.add_css_class("control-center");
        outer_scroll.set_width_request(cfg.control_center_width);
        outer_scroll.set_height_request(cfg.control_center_height);
        outer_scroll.set_hscrollbar_policy(gtk4::PolicyType::Never);
        outer_scroll.set_vscrollbar_policy(gtk4::PolicyType::Automatic);
        window.set_child(Some(&outer_scroll));

        let root = GtkBox::new(Orientation::Vertical, 0);
        root.add_css_class("control-center");
        outer_scroll.set_child(Some(&root));

        // 1. DND
        let dnd_box = GtkBox::new(Orientation::Horizontal, 8);
        dnd_box.add_css_class("widget-dnd");
        let dnd_label = Label::new(Some(&cfg.dnd_text));
        dnd_label.set_xalign(0.0);
        dnd_label.set_hexpand(true);
        let dnd_switch = Switch::new();
        dnd_switch.set_valign(Align::Center);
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

        // 2. MPRIS
        let mpris_root = GtkBox::new(Orientation::Vertical, 0);
        mpris_root.add_css_class("widget-mpris");
        mpris_root.set_visible(false);
        root.append(&mpris_root);

        let mpris_player = GtkBox::new(Orientation::Vertical, 0);
        mpris_player.add_css_class("widget-mpris-player");
        mpris_root.append(&mpris_player);

        let mpris_overlay = GtkBox::new(Orientation::Horizontal, 8);
        mpris_overlay.add_css_class("mpris-overlay");
        mpris_player.append(&mpris_overlay);

        let mpris_art = Image::from_icon_name("audio-x-generic-symbolic");
        mpris_art.set_pixel_size(cfg.mpris_image_size);
        mpris_art.set_width_request(cfg.mpris_image_size);
        mpris_art.set_height_request(cfg.mpris_image_size);
        mpris_art.set_valign(Align::Center);
        mpris_overlay.append(&mpris_art);

        let mpris_info = GtkBox::new(Orientation::Vertical, 2);
        mpris_info.set_hexpand(true);
        mpris_info.set_valign(Align::Center);
        mpris_info.add_css_class("widget-mpris-info");
        mpris_overlay.append(&mpris_info);

        let mpris_title = Label::new(None);
        mpris_title.set_xalign(0.0);
        mpris_title.set_ellipsize(pango::EllipsizeMode::End);
        mpris_title.add_css_class("widget-mpris-title");
        mpris_info.append(&mpris_title);

        let mpris_subtitle = Label::new(None);
        mpris_subtitle.set_xalign(0.0);
        mpris_subtitle.set_ellipsize(pango::EllipsizeMode::End);
        mpris_subtitle.add_css_class("widget-mpris-subtitle");
        mpris_info.append(&mpris_subtitle);

        let mpris_timeline = GtkBox::new(Orientation::Vertical, 2);
        mpris_timeline.add_css_class("widget-mpris-timeline");
        mpris_info.append(&mpris_timeline);

        let mpris_progress = ProgressBar::new();
        mpris_progress.add_css_class("widget-mpris-progress");
        mpris_timeline.append(&mpris_progress);

        let time_row = GtkBox::new(Orientation::Horizontal, 4);
        let mpris_elapsed = Label::new(Some("0:00"));
        mpris_elapsed.set_xalign(0.0);
        mpris_elapsed.set_hexpand(true);
        let mpris_duration = Label::new(Some("0:00"));
        mpris_duration.set_xalign(1.0);
        time_row.append(&mpris_elapsed);
        time_row.append(&mpris_duration);
        mpris_timeline.append(&time_row);

        let mpris_controls = GtkBox::new(Orientation::Horizontal, 2);
        mpris_controls.set_valign(Align::Center);
        mpris_overlay.append(&mpris_controls);

        let prev_btn = Button::from_icon_name("media-skip-backward-symbolic");
        let mpris_play_btn = Button::from_icon_name("media-playback-start-symbolic");
        mpris_play_btn.add_css_class("widget-mpris-play");
        let next_btn = Button::from_icon_name("media-skip-forward-symbolic");
        mpris_controls.append(&prev_btn);
        mpris_controls.append(&mpris_play_btn);
        mpris_controls.append(&next_btn);

        let mpris_state: Rc<RefCell<Option<MprisState>>> = Rc::new(RefCell::new(None));
        for (btn, method) in [
            (&prev_btn, "Previous"),
            (&mpris_play_btn, "PlayPause"),
            (&next_btn, "Next"),
        ] {
            let st = mpris_state.clone();
            let method = method.to_owned();
            btn.connect_clicked(move |_| {
                let bus_name = st.borrow().as_ref().map(|s| s.bus_name.clone());
                if let Some(bus_name) = bus_name {
                    let m = method.clone();
                    glib::spawn_future_local(async move {
                        if let Ok(conn) = gio::bus_get_future(gio::BusType::Session).await {
                            let _ = conn
                                .call_future(
                                    Some(&bus_name),
                                    "/org/mpris/MediaPlayer2",
                                    "org.mpris.MediaPlayer2.Player",
                                    &m,
                                    None,
                                    None,
                                    gio::DBusCallFlags::NONE,
                                    1000,
                                )
                                .await;
                        }
                    });
                }
            });
        }

        // 3. Volume, Mic, Backlight sliders
        let volume_box = GtkBox::new(Orientation::Horizontal, 6);
        volume_box.add_css_class("widget-volume");
        let vol_btn = Button::with_label(&cfg.volume_label);
        vol_btn.connect_clicked(|_| {
            glib::spawn_future_local(async move {
                let _ = gio::spawn_blocking(|| Command::new("pamixer").arg("-t").status()).await;
            });
        });
        let volume_scale = Scale::with_range(Orientation::Horizontal, 0.0, 100.0, 1.0);
        volume_scale.set_hexpand(true);
        volume_scale.set_draw_value(false);
        volume_box.append(&vol_btn);
        volume_box.append(&volume_scale);
        root.append(&volume_box);

        let volume_updating = Rc::new(Cell::new(false));
        let vol_guard = volume_updating.clone();
        volume_scale.connect_value_changed(move |s| {
            if !vol_guard.get() {
                let val = s.value().round() as i32;
                glib::spawn_future_local(async move {
                    let _ = gio::spawn_blocking(move || {
                        Command::new("pamixer")
                            .args(["--set-volume", &val.to_string()])
                            .status()
                    })
                    .await;
                });
            }
        });

        let mic_box = GtkBox::new(Orientation::Horizontal, 6);
        mic_box.add_css_class("widget-slider");
        let mic_btn = Button::with_label(&cfg.mic_label);
        mic_btn.connect_clicked(|_| {
            glib::spawn_future_local(async move {
                let _ = gio::spawn_blocking(|| {
                    Command::new("pamixer")
                        .args(["--default-source", "-t"])
                        .status()
                })
                .await;
            });
        });
        let mic_scale = Scale::with_range(Orientation::Horizontal, 0.0, 100.0, 1.0);
        mic_scale.set_hexpand(true);
        mic_scale.set_draw_value(false);
        mic_box.append(&mic_btn);
        mic_box.append(&mic_scale);
        root.append(&mic_box);

        let mic_updating = Rc::new(Cell::new(false));
        let mic_guard = mic_updating.clone();
        mic_scale.connect_value_changed(move |s| {
            if !mic_guard.get() {
                let val = s.value().round() as i32;
                glib::spawn_future_local(async move {
                    let _ = gio::spawn_blocking(move || {
                        Command::new("pamixer")
                            .args(["--default-source", "--set-volume", &val.to_string()])
                            .status()
                    })
                    .await;
                });
            }
        });

        let backlight_row = GtkBox::new(Orientation::Horizontal, 6);
        backlight_row.add_css_class("widget-backlight");
        let bl_label = Label::new(Some(&cfg.backlight_label));
        let backlight_scale = Scale::with_range(Orientation::Horizontal, 5.0, 100.0, 1.0);
        backlight_scale.set_hexpand(true);
        backlight_scale.set_draw_value(false);
        backlight_row.append(&bl_label);
        backlight_row.append(&backlight_scale);
        root.append(&backlight_row);

        let backlight_updating = Rc::new(Cell::new(false));
        let bl_guard = backlight_updating.clone();
        let pending = Rc::new(Cell::new(None));
        let writing = Rc::new(Cell::new(false));
        backlight_scale.connect_value_changed(move |scale| {
            if bl_guard.get() {
                return;
            }
            pending.set(Some(scale.value().round() as u32));
            if writing.replace(true) {
                return;
            }
            let pending = pending.clone();
            let writing = writing.clone();
            let scale = scale.clone();
            let guard = bl_guard.clone();
            glib::spawn_future_local(async move {
                while let Some(value) = pending.take() {
                    let result = gio::spawn_blocking(move || {
                        brightness::set_percent(value).map_err(|e| e.to_string())
                    })
                    .await;
                    if let Ok(Err(error)) = result {
                        eprintln!("Brightness slider: {error}");
                        scale.set_tooltip_text(Some(&error));
                        if let Ok(actual) = brightness::read_percent() {
                            guard.set(true);
                            scale.set_value(f64::from(actual));
                            guard.set(false);
                        }
                    } else {
                        scale.set_tooltip_text(None);
                    }
                }
                writing.set(false);
            });
        });

        // 4. Title + Clear All
        let title_box = GtkBox::new(Orientation::Horizontal, 8);
        title_box.add_css_class("widget-title");
        let title_label = Label::new(Some(&cfg.title_text));
        title_label.set_xalign(0.0);
        title_label.set_hexpand(true);
        let clear_btn = Button::with_label(&cfg.clear_button_text);
        clear_btn.set_tooltip_text(Some("Clear all notifications"));
        let cb_clear = on_action.clone();
        clear_btn.connect_clicked(move |_| cb_clear(UiAction::ClearAll));
        title_box.append(&title_label);
        title_box.append(&clear_btn);
        root.append(&title_box);

        // 5. Notifications history list
        let notifications_box = GtkBox::new(Orientation::Vertical, 0);
        notifications_box.add_css_class("widget-notifications");
        notifications_box.set_vexpand(true);
        root.append(&notifications_box);

        let history_scroll = ScrolledWindow::new();
        history_scroll.set_vexpand(true);
        history_scroll.set_hscrollbar_policy(gtk4::PolicyType::Never);
        history_scroll.set_vscrollbar_policy(gtk4::PolicyType::Automatic);
        notifications_box.append(&history_scroll);

        let history_list = ListBox::new();
        history_list.set_selection_mode(SelectionMode::None);
        history_list.add_css_class("control-center-list");
        history_scroll.set_child(Some(&history_list));

        let placeholder = GtkBox::new(Orientation::Vertical, 0);
        placeholder.add_css_class("control-center-list-placeholder");
        placeholder.set_vexpand(true);
        placeholder.set_valign(Align::Center);
        let ph_label = Label::new(Some("No Notifications"));
        placeholder.append(&ph_label);
        notifications_box.append(&placeholder);

        let cc = Rc::new(Self {
            window,
            dnd_switch,
            dnd_updating,
            mpris_root,
            mpris_art,
            mpris_title,
            mpris_subtitle,
            mpris_progress,
            mpris_elapsed,
            mpris_duration,
            mpris_play_btn,
            mpris_timeline,
            mpris_state,
            volume_scale,
            volume_updating,
            mic_scale,
            mic_updating,
            backlight_row,
            backlight_scale,
            backlight_updating,
            history_list,
            history_scroll,
            placeholder,
            history_cards: RefCell::new(HashMap::new()),
        });

        cc.sync_placeholder();
        cc
    }

    fn sync_placeholder(&self) {
        let empty = self.history_cards.borrow().is_empty();
        self.placeholder.set_visible(empty);
        self.history_scroll.set_visible(!empty);
    }

    fn refresh_hardware(&self) {
        let vol_scale = self.volume_scale.clone();
        let vol_guard = self.volume_updating.clone();
        let mic_scale = self.mic_scale.clone();
        let mic_guard = self.mic_updating.clone();
        let bl_row = self.backlight_row.clone();
        let bl_scale = self.backlight_scale.clone();
        let bl_guard = self.backlight_updating.clone();

        glib::spawn_future_local(async move {
            let (vol, mic, bl) = gio::spawn_blocking(|| {
                let vol = Command::new("pamixer")
                    .arg("--get-volume")
                    .output()
                    .ok()
                    .and_then(|o| {
                        String::from_utf8_lossy(&o.stdout)
                            .trim()
                            .parse::<f64>()
                            .ok()
                    });
                let mic = Command::new("pamixer")
                    .args(["--default-source", "--get-volume"])
                    .output()
                    .ok()
                    .and_then(|o| {
                        String::from_utf8_lossy(&o.stdout)
                            .trim()
                            .parse::<f64>()
                            .ok()
                    });
                let bl = brightness::read_percent().ok().map(f64::from);
                (vol, mic, bl)
            })
            .await
            .unwrap_or((None, None, None));

            if let Some(v) = vol {
                vol_guard.set(true);
                vol_scale.set_value(v.clamp(0.0, 100.0));
                vol_guard.set(false);
            }
            if let Some(m) = mic {
                mic_guard.set(true);
                mic_scale.set_value(m.clamp(0.0, 100.0));
                mic_guard.set(false);
            }
            match bl {
                Some(b) => {
                    bl_row.set_visible(true);
                    bl_guard.set(true);
                    bl_scale.set_value(b.clamp(5.0, 100.0));
                    bl_guard.set(false);
                }
                None => bl_row.set_visible(false),
            }
        });
    }

    fn refresh_mpris(self: &Rc<Self>) {
        let cc = Rc::clone(self);
        glib::spawn_future_local(async move {
            let data = gio::spawn_blocking(fetch_mpris_snapshot)
                .await
                .ok()
                .flatten();
            match data {
                Some(snap) => {
                    cc.mpris_root.set_visible(true);
                    cc.mpris_title.set_text(if snap.title.is_empty() {
                        "Unknown Track"
                    } else {
                        &snap.title
                    });
                    cc.mpris_subtitle.set_text(&snap.artist);
                    cc.mpris_subtitle.set_visible(!snap.artist.is_empty());
                    let play_icon = if snap.status == "Playing" {
                        "media-playback-pause-symbolic"
                    } else {
                        "media-playback-start-symbolic"
                    };
                    cc.mpris_play_btn.set_icon_name(play_icon);
                    if !snap.art_url.is_empty() {
                        let art_path = snap
                            .art_url
                            .strip_prefix("file://")
                            .unwrap_or(&snap.art_url);
                        if Path::new(art_path).is_file() {
                            let img = cc.mpris_art.clone();
                            let p = art_path.to_owned();
                            let art_sz = cc.mpris_art.pixel_size().max(24);
                            glib::spawn_future_local(async move {
                                let loaded = gio::spawn_blocking(move || {
                                    load_scaled_raw(&p, art_sz, art_sz)
                                })
                                .await
                                .ok()
                                .flatten();
                                if let Some(raw) = loaded
                                    && let Some(tex) = texture_from_raw(&raw, art_sz)
                                {
                                    img.set_paintable(Some(&tex));
                                }
                            });
                        } else {
                            cc.mpris_art.set_icon_name(Some("audio-x-generic-symbolic"));
                        }
                    } else {
                        cc.mpris_art.set_icon_name(Some("audio-x-generic-symbolic"));
                    }

                    cc.update_mpris_timeline(snap.position_us, snap.length_us);
                    *cc.mpris_state.borrow_mut() = Some(MprisState {
                        bus_name: snap.bus_name,
                        status: snap.status,
                        position_us: snap.position_us,
                        length_us: snap.length_us,
                    });
                }
                None => {
                    cc.mpris_root.set_visible(false);
                    *cc.mpris_state.borrow_mut() = None;
                }
            }
        });
    }

    fn update_mpris_timeline(&self, pos_us: i64, len_us: i64) {
        if len_us > 0 {
            self.mpris_timeline.set_visible(true);
            self.mpris_progress
                .set_fraction((pos_us as f64 / len_us as f64).clamp(0.0, 1.0));
            self.mpris_elapsed.set_text(&fmt_duration(pos_us));
            self.mpris_duration.set_text(&fmt_duration(len_us));
        } else {
            self.mpris_timeline.set_visible(false);
        }
    }
}

struct MprisSnapshot {
    bus_name: String,
    status: String,
    title: String,
    artist: String,
    art_url: String,
    position_us: i64,
    length_us: i64,
}

fn fetch_mpris_snapshot() -> Option<MprisSnapshot> {
    let bus = bus::connect(gio::BusType::Session).ok()?;
    let names = bus::call(
        &bus,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "ListNames",
        None,
    )
    .ok()?;
    let mut names: Vec<String> = names.child_value(0).get()?;
    names.sort();

    let mut best: Option<(u8, MprisSnapshot)> = None;
    for name in names
        .into_iter()
        .filter(|n| n.starts_with("org.mpris.MediaPlayer2."))
    {
        let Ok(props) = bus::properties(
            &bus,
            &name,
            "/org/mpris/MediaPlayer2",
            "org.mpris.MediaPlayer2.Player",
        ) else {
            continue;
        };
        let status = props
            .lookup::<String>("PlaybackStatus")
            .ok()
            .flatten()
            .unwrap_or_default();
        let rank = match status.as_str() {
            "Playing" => 3,
            "Paused" => 2,
            _ => 1,
        };
        if best.as_ref().is_some_and(|(r, _)| rank <= *r) {
            continue;
        }
        let meta_val = props.lookup_value("Metadata", None);
        let meta = VariantDict::new(meta_val.as_ref());
        let title = meta
            .lookup::<String>("xesam:title")
            .ok()
            .flatten()
            .unwrap_or_default();
        let artist = meta
            .lookup::<Vec<String>>("xesam:artist")
            .ok()
            .flatten()
            .unwrap_or_default()
            .join(", ");
        let art_url = meta
            .lookup::<String>("mpris:artUrl")
            .ok()
            .flatten()
            .unwrap_or_default();
        let length_us = meta
            .lookup_value("mpris:length", None)
            .and_then(|v| v.get::<i64>().or_else(|| v.get::<u64>().map(|n| n as i64)))
            .unwrap_or(0);
        let position_us = props
            .lookup_value("Position", None)
            .and_then(|v| v.get::<i64>())
            .unwrap_or(0);

        best = Some((
            rank,
            MprisSnapshot {
                bus_name: name,
                status,
                title,
                artist,
                art_url,
                position_us,
                length_us,
            },
        ));
        if rank == 3 {
            break;
        }
    }
    best.map(|(_, s)| s)
}

fn fmt_duration(us: i64) -> String {
    let secs = (us.max(0) / 1_000_000) as u64;
    format!("{}:{:02}", secs / 60, secs % 60)
}

pub struct NotifyUi {
    config: RefCell<NotifyConfig>,
    base_provider: CssProvider,
    user_provider: CssProvider,
    popup_window: Window,
    popup_list: ListBox,
    popup_cards: RefCell<HashMap<u32, Rc<CardHandle>>>,
    popup_timers: RefCell<HashMap<u32, SourceId>>,
    control_center: Rc<ControlCenterWidgets>,
    backdrops: RefCell<Vec<Window>>,
    on_action: ActionCallback,
    _mpris_subs: RefCell<Vec<gio::SignalSubscription>>,
}

impl NotifyUi {
    pub fn new(app: &Application, cfg: NotifyConfig, on_action: ActionCallback) -> Rc<Self> {
        let base_provider = CssProvider::new();
        base_provider.load_from_string(BASE_CSS);
        let user_provider = CssProvider::new();

        if let Some(display) = gdk::Display::default() {
            gtk4::style_context_add_provider_for_display(
                &display,
                &base_provider,
                gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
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
        popup_window.set_namespace(Some("swaync-notification-window"));
        popup_window.set_keyboard_mode(KeyboardMode::None);

        let popup_list = ListBox::new();
        popup_list.set_selection_mode(SelectionMode::None);
        popup_list.add_css_class("floating-notifications");
        popup_window.set_child(Some(&popup_list));
        popup_window.set_visible(false);

        let control_center = ControlCenterWidgets::new(app, &cfg, on_action.clone());
        let ui = Rc::new(Self {
            config: RefCell::new(cfg.clone()),
            base_provider,
            user_provider,
            popup_window,
            popup_list,
            popup_cards: RefCell::new(HashMap::new()),
            popup_timers: RefCell::new(HashMap::new()),
            control_center,
            backdrops: RefCell::default(),
            on_action,
            _mpris_subs: RefCell::new(Vec::new()),
        });

        ui.apply_window_geometry(&cfg);
        ui.reload_css();
        ui.setup_mpris_watchers();
        ui
    }

    fn apply_window_geometry(&self, cfg: &NotifyConfig) {
        self.popup_window.set_layer(match cfg.layer {
            SurfaceLayer::Overlay => Layer::Overlay,
            SurfaceLayer::Top => Layer::Top,
        });
        self.popup_window
            .set_anchor(Edge::Top, cfg.position_y == PositionY::Top);
        self.popup_window
            .set_anchor(Edge::Bottom, cfg.position_y == PositionY::Bottom);
        self.popup_window
            .set_anchor(Edge::Left, cfg.position_x == PositionX::Left);
        self.popup_window
            .set_anchor(Edge::Right, cfg.position_x == PositionX::Right);
        self.popup_window.set_margin(Edge::Top, 4);

        let cc = &self.control_center.window;
        cc.set_layer(match cfg.control_center_layer {
            SurfaceLayer::Overlay => Layer::Overlay,
            SurfaceLayer::Top => Layer::Top,
        });
        cc.set_margin(Edge::Top, cfg.control_center_margin_top);
        cc.set_margin(Edge::Bottom, cfg.control_center_margin_bottom);
        cc.set_margin(Edge::Left, cfg.control_center_margin_left);
        cc.set_margin(Edge::Right, cfg.control_center_margin_right);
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
                    && ui.control_center.window.is_visible()
                {
                    ui.control_center.refresh_mpris();
                }
            },
        );
        let weak2 = Rc::downgrade(self);
        let sub_owners = bus::watch_owners(&conn, move |name| {
            if name.starts_with("org.mpris.MediaPlayer2.")
                && let Some(ui) = weak2.upgrade()
                && ui.control_center.window.is_visible()
            {
                ui.control_center.refresh_mpris();
            }
        });
        *self._mpris_subs.borrow_mut() = vec![sub_props, sub_owners];

        let weak_tick = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_secs(1), move || {
            let Some(ui) = weak_tick.upgrade() else {
                return ControlFlow::Break;
            };
            if ui.control_center.window.is_visible() {
                let mut state = ui.control_center.mpris_state.borrow_mut();
                if let Some(s) = state.as_mut()
                    && s.status == "Playing"
                    && s.length_us > 0
                {
                    s.position_us = (s.position_us + 1_000_000).min(s.length_us);
                    ui.control_center
                        .update_mpris_timeline(s.position_us, s.length_us);
                }
            }
            ControlFlow::Continue
        });
    }

    pub fn reload_css(&self) {
        let _ = &self.base_provider;
        if let Some(path) = css_path() {
            self.user_provider.load_from_path(&path);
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

    pub fn set_panel_open(&self, open: bool) {
        let panel = &self.control_center.window;
        if open == panel.is_visible() {
            return;
        }
        if open {
            // Catch outside clicks without changing the panel's geometry or
            // intercepting input when it is closed.
            for monitor in WidgetExt::display(panel)
                .monitors()
                .iter::<gdk::Monitor>()
                .flatten()
            {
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
                backdrop.set_exclusive_zone(-1);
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
            self.control_center.refresh_hardware();
            self.control_center.refresh_mpris();
            self.control_center.window.present();
        } else {
            panel.set_visible(false);
            for backdrop in self.backdrops.borrow_mut().drain(..) {
                backdrop.close();
            }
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

        // Update or prepend history card
        if let Some(card) = self.control_center.history_cards.borrow().get(&id).cloned() {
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

        if show_popup {
            if let Some(card) = self.popup_cards.borrow().get(&id).cloned() {
                card.update(param, &cfg, &self.on_action);
            } else {
                let card = CardHandle::new(param, &cfg, false, self.on_action.clone());
                self.popup_list.prepend(&card.row);
                self.popup_cards.borrow_mut().insert(id, card);
            }
            self.popup_window.set_visible(true);
            self.reset_popup_timer(id, timeout_secs);
        }
    }

    fn reset_popup_timer(&self, id: u32, timeout_secs: Option<u32>) {
        if let Some(old) = self.popup_timers.borrow_mut().remove(&id) {
            old.remove();
        }
        if let Some(secs) = timeout_secs {
            let cb = self.on_action.clone();
            let source = glib::timeout_add_seconds_local_once(secs, move || {
                cb(UiAction::Close {
                    id,
                    reason: super::model::REASON_EXPIRED,
                });
            });
            self.popup_timers.borrow_mut().insert(id, source);
        }
    }

    pub fn hide_popup(&self, id: u32) {
        if let Some(timer) = self.popup_timers.borrow_mut().remove(&id) {
            timer.remove();
        }
        if let Some(card) = self.popup_cards.borrow_mut().remove(&id) {
            self.popup_list.remove(&card.row);
        }
        if self.popup_cards.borrow().is_empty() {
            self.popup_window.set_visible(false);
        }
    }

    pub fn hide_all_popups(&self) {
        for (_, timer) in self.popup_timers.borrow_mut().drain() {
            timer.remove();
        }
        for (_, card) in self.popup_cards.borrow_mut().drain() {
            self.popup_list.remove(&card.row);
        }
        self.popup_window.set_visible(false);
    }

    pub fn remove_notification(&self, id: u32) {
        self.hide_popup(id);
        if let Some(card) = self.control_center.history_cards.borrow_mut().remove(&id) {
            self.control_center.history_list.remove(&card.row);
        }
        self.control_center.sync_placeholder();
    }

    pub fn clear_all(&self) {
        self.hide_all_popups();
        for (_, card) in self.control_center.history_cards.borrow_mut().drain() {
            self.control_center.history_list.remove(&card.row);
        }
        self.control_center.sync_placeholder();
    }
}
