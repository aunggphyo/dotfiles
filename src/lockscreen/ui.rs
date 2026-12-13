use super::glass::Glass;
use gtk4::{gdk, glib, pango, prelude::*};
use std::{path::Path, rc::Rc};
use zeroize::Zeroizing;

pub(super) struct View {
    pub window: gtk4::Window,
    pub entry: gtk4::Entry,
    pub reveal: gtk4::ToggleButton,
    pub submit: gtk4::Button,
    pub message: gtk4::Label,
    _editor_children: Option<gio::ListModel>,
}
fn font(label: &gtk4::Label, pixels: f64, weight: pango::Weight) {
    let attributes = pango::AttrList::new();
    attributes.insert(pango::AttrSize::new_size_absolute(
        (pixels * f64::from(pango::SCALE)).round() as i32,
    ));
    attributes.insert(pango::AttrInt::new_weight(weight));
    label.set_attributes(Some(&attributes));
}
fn icon(name: &str, size: i32) -> gtk4::Image {
    let image = gtk4::Image::from_icon_name(crate::icons::symbolic(name));
    image.set_pixel_size(size);
    image
}
impl View {
    pub fn new(
        app: &gtk4::Application,
        assets: &Path,
        user: &str,
        on_submit: Rc<dyn Fn(Zeroizing<Vec<u8>>)>,
    ) -> Self {
        let window = gtk4::Window::builder()
            .application(app)
            .decorated(false)
            .title("Arch Lock Screen")
            .build();
        window.add_css_class("arch-lock");
        window.set_cursor_from_name(Some("none"));
        window.connect_close_request(|_| glib::Propagation::Stop);
        let overlay = gtk4::Overlay::new();
        let sizing = gtk4::DrawingArea::new();
        overlay.set_child(Some(&sizing));
        let wallpaper = gtk4::Picture::for_filename(assets.join("eclipse-mountains.png"));
        wallpaper.set_content_fit(gtk4::ContentFit::Cover);
        wallpaper.set_can_shrink(true);
        wallpaper.set_can_target(false);
        overlay.add_overlay(&wallpaper);
        let canvas = gtk4::Fixed::new();
        overlay.add_overlay(&canvas);
        window.set_child(Some(&overlay));
        let clock = gtk4::Label::new(None);
        let date = gtk4::Label::new(None);
        date.add_css_class("lock-muted");
        let update_clock = {
            let clock = clock.downgrade();
            let date = date.downgrade();
            move || {
                let (Some(clock), Some(date)) = (clock.upgrade(), date.upgrade()) else {
                    return glib::ControlFlow::Break;
                };
                if let Ok(now) = glib::DateTime::now_local() {
                    if let Ok(value) = now.format("%I:%M:%S %p") {
                        clock.set_label(&value);
                    }
                    if let Ok(value) = now.format("%a, %d %b %Y") {
                        date.set_label(&value.to_uppercase());
                    }
                }
                glib::ControlFlow::Continue
            }
        };
        update_clock();
        glib::timeout_add_seconds_local(1, update_clock);
        let avatar = gtk4::Picture::for_filename(assets.join("profile-avatar.png"));
        avatar.set_content_fit(gtk4::ContentFit::Cover);
        avatar.set_can_shrink(true);
        let portrait = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        portrait.add_css_class("lock-avatar");
        portrait.set_overflow(gtk4::Overflow::Hidden);
        portrait.append(&avatar);
        avatar.set_hexpand(true);
        avatar.set_vexpand(true);
        let username = gtk4::Label::new(Some(user));
        font(&username, 18., pango::Weight::Medium);
        let input = gtk4::Overlay::new();
        input.add_css_class("lock-input");
        let glass = Glass::new(&overlay, &wallpaper);
        input.set_child(Some(&glass));
        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        row.set_margin_start(15);
        row.set_margin_end(8);
        row.set_valign(gtk4::Align::Center);
        let lock_icon = icon("lock", 18);
        lock_icon.add_css_class("lock-muted");
        row.append(&lock_icon);
        let entry = gtk4::Entry::new();
        entry.set_placeholder_text(Some("Password"));
        entry.set_visibility(false);
        entry.set_invisible_char(Some('●'));
        gtk4::prelude::EntryExt::set_alignment(&entry, 0.5);
        entry.set_has_frame(false);
        entry.set_hexpand(true);
        entry.set_margin_start(11);
        entry.set_margin_end(4);
        entry.set_input_purpose(gtk4::InputPurpose::Password);
        entry.set_input_hints(
            gtk4::InputHints::PRIVATE
                | gtk4::InputHints::NO_SPELLCHECK
                | gtk4::InputHints::NO_EMOJI,
        );
        let editor_children = entry.delegate().and_downcast::<gtk4::Text>().map(|editor| {
            editor.set_cursor_from_name(Some("none"));
            // GtkText restores its I-beam when the mouse moves after typing.
            editor.connect_cursor_notify(|editor| {
                if editor.cursor().and_then(|cursor| cursor.name()).as_deref() != Some("none") {
                    editor.set_cursor_from_name(Some("none"));
                }
            });
            // The editor's context menu has its own Wayland surface.
            let children = editor.observe_children();
            children.connect_items_changed(|children, position, _, added| {
                for index in position..position + added {
                    if let Some(popup) = children.item(index).and_downcast::<gtk4::Popover>() {
                        popup.set_cursor_from_name(Some("none"));
                    }
                }
            });
            children
        });
        row.append(&entry);
        let reveal = gtk4::ToggleButton::new();
        reveal.set_child(Some(&icon("eye", 16)));
        reveal.set_size_request(30, 30);
        reveal.add_css_class("lock-icon-button");
        reveal.update_property(&[gtk4::accessible::Property::Label("Show password")]);
        row.append(&reveal);
        let submit = gtk4::Button::new();
        submit.set_child(Some(&icon("arrow-right", 16)));
        submit.set_size_request(30, 30);
        submit.add_css_class("lock-icon-button");
        submit.update_property(&[gtk4::accessible::Property::Label("Sign in")]);
        row.append(&submit);
        input.add_overlay(&row);
        let shown = entry.clone();
        reveal.connect_toggled(move |button| {
            shown.set_visibility(button.is_active());
            button.set_child(Some(&icon(
                if button.is_active() { "eye-off" } else { "eye" },
                16,
            )));
            button.update_property(&[gtk4::accessible::Property::Label(if button.is_active() {
                "Hide password"
            } else {
                "Show password"
            })]);
        });
        let focus = gtk4::EventControllerFocus::new();
        let active_glass = glass.downgrade();
        focus.connect_enter(move |_| {
            if let Some(glass) = active_glass.upgrade() {
                glass.focus(true);
            }
        });
        let inactive_glass = glass.downgrade();
        focus.connect_leave(move |_| {
            if let Some(glass) = inactive_glass.upgrade() {
                glass.focus(false);
            }
        });
        entry.add_controller(focus);
        let send = {
            let entry = entry.clone();
            let reveal = reveal.clone();
            move || {
                if !entry.is_editable() {
                    return;
                }
                let password = Zeroizing::new(entry.text().as_bytes().to_vec());
                entry.set_text("");
                reveal.set_active(false);
                on_submit(password);
            }
        };
        let send = Rc::new(send);
        let clicked = send.clone();
        submit.connect_clicked(move |_| clicked());
        entry.connect_activate(move |_| send());
        let message = gtk4::Label::new(None);
        message.add_css_class("lock-muted");
        message.set_wrap(true);
        font(&message, 13., pango::Weight::Normal);
        for child in [
            &clock.clone().upcast::<gtk4::Widget>(),
            &date.clone().upcast(),
            &portrait.clone().upcast(),
            &username.clone().upcast(),
            &input.clone().upcast(),
            &message.clone().upcast(),
        ] {
            canvas.put(child, 0., 0.);
        }
        let power = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        for (name, label, action) in [
            ("power", "Shutdown", "poweroff"),
            ("rotate-cw", "Reboot", "reboot"),
            ("moon", "Suspend", "suspend"),
        ] {
            let button = gtk4::Button::new();
            button.set_child(Some(&icon(name, 24)));
            button.add_css_class("lock-icon-button");
            button.set_size_request(64, 40);
            button.update_property(&[gtk4::accessible::Property::Label(label)]);
            button.connect_clicked(move |_| {
                let _ = crate::workflows::runtime::background(&["__session-lock", action]);
            });
            power.append(&button);
            if action != "suspend" {
                let spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
                spacer.set_size_request(16, 40);
                spacer.set_halign(gtk4::Align::Center);
                let line = gtk4::Separator::new(gtk4::Orientation::Vertical);
                line.set_size_request(1, 18);
                line.set_valign(gtk4::Align::Center);
                line.set_margin_start(7);
                spacer.append(&line);
                power.append(&spacer);
            }
        }
        canvas.put(&power, 0., 0.);
        let date_style = date.clone();
        let message_layout = message.clone();
        sizing.connect_resize(move |_, width, height| {
            let w = f64::from(width);
            let h = f64::from(height);
            let scale = (h / 1080.).min(w / 800.).clamp(0.5, 1.5);
            let field_width = (420. * scale.max(0.8)).round().min(w - 36.);
            let field_height = (48. * scale.max(0.9)).round();
            clock.set_size_request(width, (140. * scale).round() as i32);
            font(&clock, 115. * scale, pango::Weight::Medium);
            canvas.move_(&clock, 0., h / 2. - 345. * scale);
            date.set_size_request(width, (20. * scale).round() as i32);
            font(&date, 15. * scale, pango::Weight::Semibold);
            if let Some(attrs) = date_style.attributes() {
                attrs.insert(pango::AttrInt::new_letter_spacing(
                    (2.5 * scale * f64::from(pango::SCALE)) as i32,
                ));
            }
            canvas.move_(&date, 0., h / 2. - 185. * scale);
            let top = (h / 2. - 84. * scale).round();
            let avatar_size = (88. * scale).round();
            portrait.set_size_request(avatar_size as i32, avatar_size as i32);
            canvas.move_(&portrait, (w - avatar_size) / 2., top);
            let name_top = top + avatar_size + (14. * scale).round();
            username.set_size_request(field_width as i32, field_height as i32);
            canvas.move_(&username, (w - field_width) / 2., name_top);
            let field_top = name_top + field_height + (14. * scale).round();
            input.set_size_request(field_width as i32, field_height as i32);
            canvas.move_(&input, (w - field_width) / 2., field_top);
            message_layout.set_size_request(field_width as i32, -1);
            canvas.move_(
                &message_layout,
                (w - field_width) / 2.,
                field_top + field_height + 14. * scale,
            );
            canvas.move_(&power, (w - 224.) / 2., h - 98.);
        });
        let focus = entry.clone();
        window.connect_map(move |_| {
            focus.grab_focus();
        });
        Self {
            window,
            entry,
            reveal,
            submit,
            message,
            _editor_children: editor_children,
        }
    }
    pub fn busy(&self, busy: bool) {
        self.entry.set_editable(!busy);
        self.reveal.set_sensitive(!busy);
        self.submit.set_sensitive(!busy);
        self.entry
            .set_placeholder_text(Some(if busy { "Signing in…" } else { "Password" }));
        self.entry.set_text("");
        self.reveal.set_active(false);
    }
}
pub(super) fn style(display: &gdk::Display) {
    crate::icons::setup(display);
    let provider = gtk4::CssProvider::new();
    provider.load_from_string(".arch-lock { background: #080d13; color: #d7dce5; font-family: 'JetBrainsMono Nerd Font'; } .arch-lock entry { background: transparent; color: #d7dce5; font-size: 15px; border: none; box-shadow: none; outline: none; padding: 0; min-width: 0; min-height: 0; } .arch-lock entry text { caret-color: transparent; -gtk-secondary-caret-color: transparent; } .arch-lock entry placeholder { color: #8493a7; } .arch-lock entry selection { background: #aeb7c4; color: #101b28; } .arch-lock .lock-muted { color: #8493a7; } .arch-lock .lock-icon-button { background: transparent; color: #d7dce5; border: none; box-shadow: none; padding: 0; min-width: 0; min-height: 0; border-radius: 6px; } .arch-lock .lock-icon-button:hover, .arch-lock .lock-icon-button:focus-visible { background: rgba(146,154,166,0.078); } .arch-lock .lock-icon-button:active { background: rgba(146,154,166,0.14); } .arch-lock .lock-icon-button:disabled { opacity: 0.38; } .arch-lock .lock-avatar { border-radius: 9999px; }");
    gtk4::style_context_add_provider_for_display(
        display,
        &provider,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}
