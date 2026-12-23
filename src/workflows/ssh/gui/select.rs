//! Select buttons keep a committed value independent of transient popup focus.
use super::*;

// Match DeviceSelector::build and place_menu in notify/quick.rs. GTK handles
// the placement of our native popover relative to its parent window.
const GAP: i32 = 8;
const INPUT_ICON: i32 = 14;
const OPTION_ICON: i32 = 16;
const MAX_LIST_HEIGHT: i32 = 224;

pub(super) fn plain(values: &[&str]) -> (gtk::MenuButton, gtk::SingleSelection) {
    control(values, &[])
}

pub(super) fn control(
    values: &[&str],
    icons: &'static [&'static str],
) -> (gtk::MenuButton, gtk::SingleSelection) {
    let trigger = gtk::MenuButton::new();
    trigger.add_css_class("ssh-select");
    let row = gtk::Box::new(gtk::Orientation::Horizontal, GAP);
    let leading = (!icons.is_empty()).then(|| {
        let stack = gtk::Stack::new();
        for glyph in icons {
            stack.add_named(&outline(glyph, INPUT_ICON), Some(glyph));
        }
        row.append(&stack);
        stack
    });
    let text = option_label("");
    row.append(&text);
    let chevron = outline("chevron-down", INPUT_ICON);
    chevron.add_css_class("ssh-input-action");
    row.append(&chevron);
    trigger.set_child(Some(&row));
    let model = options(&trigger, &trigger, values, icons);
    let update = move |model: &gtk::SingleSelection| {
        if let Some(value) = model.selected_item().and_downcast::<gtk::StringObject>() {
            text.set_label(&value.string());
            text.set_tooltip_text(Some(&value.string()));
            if let Some(stack) = &leading
                && let Some(glyph) = icons.get(model.selected() as usize)
            {
                stack.set_visible_child_name(glyph);
            }
        }
    };
    update(&model);
    model.connect_selected_notify(update);
    (trigger, model)
}

fn option_label(value: &str) -> gtk::Label {
    let text = ellipsized(value);
    text.set_single_line_mode(true);
    text.set_max_width_chars(1);
    text.set_hexpand(true);
    text
}

// The text entry remains editable for custom paths and the file chooser.
// Align the saved choices with the entire identity field, including its buttons.
pub(super) fn identities(row: &gtk::Box, entry: &gtk::Entry, paths: &[String]) {
    let trigger = gtk::MenuButton::builder()
        .tooltip_text("Choose saved identity")
        .build();
    trigger.add_css_class("ssh-select");
    trigger.add_css_class("ssh-identity-trigger");
    // Keep the path editable while presenting one background for the full anchor.
    let weak = row.downgrade();
    trigger.connect_active_notify(move |trigger| {
        if let Some(row) = weak.upgrade() {
            if trigger.is_active() {
                row.add_css_class("open");
            } else {
                row.remove_css_class("open");
            }
        }
    });
    entry.set_valign(gtk::Align::Center);
    trigger.update_property(&[gtk::accessible::Property::Label("Choose saved identity")]);
    trigger.set_child(Some(&outline("chevron-down", INPUT_ICON)));
    segments::trailing(row, &trigger);
    let titles = paths
        .iter()
        .map(|path| identity_location(path))
        .collect::<Vec<_>>();
    let model = options(
        &trigger,
        row,
        &titles.iter().map(String::as_str).collect::<Vec<_>>(),
        &vec!["file-key"; paths.len()],
    );
    model.set_autoselect(false);
    model.set_can_unselect(true);
    let paths = Rc::new(paths.to_vec());
    let sync = {
        let paths = paths.clone();
        let model = model.clone();
        move |entry: &gtk::Entry| {
            let value = entry.text();
            let index = paths.iter().position(|path| path == value.as_str());
            model.set_selected(index.map_or(gtk::INVALID_LIST_POSITION, |i| i as u32));
        }
    };
    sync(entry);
    entry.connect_changed(sync);
    let weak = entry.downgrade();
    model.connect_selected_notify(move |model| {
        if let Some(path) = paths.get(model.selected() as usize)
            && let Some(entry) = weak.upgrade()
            && entry.text().as_str() != path
        {
            entry.set_text(path);
        }
    });
}

fn options(
    trigger: &gtk::MenuButton,
    anchor: &impl IsA<gtk::Widget>,
    values: &[&str],
    icons: &[&'static str],
) -> gtk::SingleSelection {
    let model = gtk::SingleSelection::new(Some(gtk::StringList::new(values)));
    let popup = action_menu::popup(trigger, "ssh-options");
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    list.set_accessible_role(gtk::AccessibleRole::ListBox);
    let mut rows = Vec::new();
    for (index, title) in values.iter().enumerate() {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, GAP);
        if let Some(glyph) = icons.get(index) {
            line.append(&outline(glyph, OPTION_ICON));
        }
        line.append(&option_label(title));
        let check = outline("check", OPTION_ICON);
        line.append(&check);
        let choice = gtk::Button::builder()
            .child(&line)
            .accessible_role(gtk::AccessibleRole::Option)
            .build();
        choice.set_tooltip_text(Some(title));
        choice.update_property(&[gtk::accessible::Property::Label(title)]);
        let current = model.downgrade();
        let weak = popup.downgrade();
        choice.connect_clicked(move |_| {
            if let Some(popup) = weak.upgrade().filter(|p| p.is_mapped())
                && let Some(current) = current.upgrade()
            {
                popup.popdown();
                current.set_selected(index as u32);
            }
        });
        list.append(&choice);
        rows.push((choice, check));
    }
    let choices = rows
        .iter()
        .map(|(button, _)| button.downgrade())
        .collect::<Vec<_>>();
    let mark = move |model: &gtk::SingleSelection| {
        for (i, (button, check)) in rows.iter().enumerate() {
            let selected = i as u32 == model.selected();
            if selected {
                button.add_css_class("committed");
            } else {
                button.remove_css_class("committed");
            }
            check.set_opacity(if selected { 1. } else { 0. });
            button.update_state(&[gtk::accessible::State::Selected(Some(selected))]);
        }
    };
    mark(&model);
    model.connect_selected_notify(mark);
    let scroll = scrolled(&list);
    scroll.set_vexpand(false);
    scroll.set_max_content_height(MAX_LIST_HEIGHT);
    scroll.set_propagate_natural_height(true);
    popup.set_child(Some(&scroll));
    // GtkPopover measures before its show signal. Size the existing surface
    // from the current allocation before every open, including after a resize.
    let anchor = anchor.as_ref().downgrade();
    trigger.set_create_popup_func(move |button| {
        if let Some(anchor) = anchor.upgrade()
            && let Some(menu) = button.popover()
        {
            // Include the border around the combined identity field.
            let width = anchor
                .compute_bounds(button)
                .map_or_else(|| anchor.width(), |bounds| bounds.width().round() as i32);
            menu.set_width_request(width);
        }
    });
    let selected = model.clone();

    popup.connect_map(move |_| {
        let pos = if selected.selected() == gtk::INVALID_LIST_POSITION {
            0
        } else {
            selected.selected()
        };
        if let Some(row) = choices.get(pos as usize).and_then(glib::WeakRef::upgrade) {
            row.grab_focus();
        }
    });
    let open = gtk::EventControllerKey::new();
    let weak = trigger.downgrade();
    open.connect_key_pressed(move |_, key, _, _| {
        if matches!(key, gtk::gdk::Key::Up | gtk::gdk::Key::Down)
            && let Some(trigger) = weak.upgrade()
            && !trigger.is_active()
        {
            trigger.popup();
            if let Some(menu) = trigger.popover() {
                menu.add_css_class("keyboard");
            }
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    trigger.add_controller(open);
    let pointer = gtk::EventControllerMotion::new();
    let weak = popup.downgrade();
    let point = move |_: &gtk::EventControllerMotion, _: f64, _: f64| {
        if let Some(menu) = weak.upgrade() {
            menu.remove_css_class("keyboard");
            menu.add_css_class("pointing");
        }
    };
    pointer.connect_enter(point.clone());
    pointer.connect_motion(point);
    let weak = popup.downgrade();
    pointer.connect_leave(move |_| {
        if let Some(menu) = weak.upgrade() {
            menu.remove_css_class("pointing");
        }
    });
    list.add_controller(pointer);
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = popup.downgrade();
    keys.connect_key_pressed(move |_, key, _, _| {
        use gtk::gdk::Key;
        let Some(menu) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        match key {
            Key::Escape => menu.popdown(),
            Key::Up | Key::Down | Key::Home | Key::End => {
                let target = match key {
                    Key::Home => list.first_child(),
                    Key::End => list.last_child(),
                    Key::Up => list.focus_child().and_then(|w| w.prev_sibling()),
                    _ => list.focus_child().and_then(|w| w.next_sibling()),
                };
                menu.add_css_class("keyboard");
                if let Some(row) = target {
                    row.grab_focus();
                }
            }
            Key::Return | Key::KP_Enter | Key::space => {
                if let Some(row) = list.focus_child().and_downcast::<gtk::Button>() {
                    row.emit_clicked();
                }
            }
            Key::Tab | Key::ISO_Left_Tab => {
                menu.add_css_class("keyboard");
                return glib::Propagation::Proceed;
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    popup.add_controller(keys);
    popup.connect_closed(|p| {
        p.remove_css_class("keyboard");
        p.remove_css_class("pointing");
    });
    model
}

#[cfg(test)]
#[test]
#[ignore = "requires a graphical GTK session"]
fn focus_does_not_commit_and_reopening_reuses_the_popup() {
    gtk::init().unwrap();
    let app = gtk::Application::new(None::<&str>, gio::ApplicationFlags::NON_UNIQUE);
    app.register(gio::Cancellable::NONE).unwrap();
    let window = gtk::ApplicationWindow::builder()
        .application(&app)
        .title("SSH Manager")
        .default_width(500)
        .default_height(360)
        .build();
    window.add_css_class("ssh-manager");
    let css = gtk::CssProvider::new();
    window::apply_palette(&css, true);
    gtk::style_context_add_provider_for_display(
        &gtk::prelude::WidgetExt::display(&window),
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let (button, model) = plain(&["First", "A very long second option that should ellipsize"]);
    button.set_halign(gtk::Align::Center);
    button.set_valign(gtk::Align::Center);
    button.set_width_request(210);
    window.set_child(Some(&button));
    window.present();
    let ctx = glib::MainContext::default();
    let wait = |widget: &gtk::Widget| {
        for _ in 0..100 {
            if window.is_active() && widget.is_mapped() && widget.width() > 0 {
                return;
            }
            ctx.block_on(glib::timeout_future(std::time::Duration::from_millis(20)));
        }
        panic!("Missing allocation for {}", widget.type_());
    };
    wait(button.as_ref());
    button.popup();
    let popup = button.popover().unwrap();
    wait(popup.as_ref());
    assert!(!popup.has_arrow());
    assert!(button.height() >= 30);
    assert_eq!(popup.height(), 2 * 30 + 10); // Two rows, padding and border.
    assert_eq!(button.width(), popup.width());
    let controller = popup
        .observe_controllers()
        .iter::<glib::Object>()
        .flatten()
        .find_map(|item| item.downcast::<gtk::EventControllerKey>().ok())
        .unwrap();
    let send = |key: gtk::gdk::Key| {
        assert!(controller.emit_by_name::<bool>(
            "key-pressed",
            &[&key, &0u32, &gtk::gdk::ModifierType::empty()]
        ))
    };
    use gtk::gdk::Key;
    send(Key::Down);
    assert_eq!(model.selected(), 0);
    send(Key::Escape);
    assert_eq!(model.selected(), 0);
    assert!(!popup.is_mapped());
    // A reopened menu must follow the allocation, even when its labels are longer.
    button.set_width_request(164);
    for _ in 0..100 {
        if button.width() == 164 {
            break;
        }
        ctx.block_on(glib::timeout_future(std::time::Duration::from_millis(20)));
    }
    assert_eq!(button.width(), 164);
    button.popup();
    wait(popup.as_ref());
    assert_eq!(popup.width(), button.width());
    assert_eq!(button.popover().unwrap(), popup);
    send(Key::Down);
    send(Key::Return);
    assert_eq!(model.selected(), 1);
    assert!(!popup.is_mapped());
    window.destroy();
}
