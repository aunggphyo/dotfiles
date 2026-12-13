use super::{window::Manager, *};

pub(super) struct ActionMenu {
    list: gtk::Box,
    trigger: glib::WeakRef<gtk::MenuButton>,
}

impl ActionMenu {
    pub fn new(trigger: &gtk::MenuButton) -> Self {
        let list = gtk::Box::new(gtk::Orientation::Vertical, 1);
        let popover = popup(trigger, "ssh-actions");
        popover.set_child(Some(&list));
        // GTK can suppress :focus-visible after a pointer-opened popover takes
        // keyboard input. Keep the highlight on the actual navigation target.
        popover.connect_closed(|menu| menu.remove_css_class("keyboard"));
        trigger.add_css_class("ssh-action-trigger");

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let menu = popover.downgrade();
        keys.connect_key_pressed(move |_, key, _, _| {
            use gtk::gdk::Key;
            let Some(menu) = menu.upgrade() else {
                return glib::Propagation::Proceed;
            };
            match key {
                Key::Escape => menu.popdown(),
                Key::Up | Key::Down => {
                    let direction = if key == Key::Up {
                        gtk::DirectionType::TabBackward
                    } else {
                        gtk::DirectionType::TabForward
                    };
                    menu.add_css_class("keyboard");
                    menu.child_focus(direction);
                }
                Key::Tab | Key::ISO_Left_Tab => {
                    menu.add_css_class("keyboard");
                    return glib::Propagation::Proceed;
                }
                Key::Return | Key::KP_Enter => {
                    if let Some(button) = menu
                        .child()
                        .and_then(|list| list.focus_child())
                        .and_downcast::<gtk::Button>()
                        && button.is_sensitive()
                    {
                        button.emit_clicked();
                    }
                }
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        popover.add_controller(keys);
        Self {
            list,
            trigger: trigger.downgrade(),
        }
    }

    pub fn separator(&self) {
        self.list
            .append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    }

    pub fn item(
        &self,
        title: &str,
        glyph: &'static str,
        manager: &Rc<Manager>,
        action: impl Fn(&Rc<Manager>) + 'static,
    ) -> gtk::Button {
        let row = action_caption(glyph, title);
        let button = gtk::Button::builder().child(&row).build();
        button.update_property(&[gtk::accessible::Property::Label(title)]);
        let motion = gtk::EventControllerMotion::new();
        // A pointer can stay over one item while the keyboard moves focus to another.
        // Resume pointer selection on motion even without crossing a row boundary.
        let focus_item = |motion: &gtk::EventControllerMotion, _, _| {
            if let Some(item) = motion.widget() {
                if let Some(menu) = item.ancestor(gtk::Popover::static_type()) {
                    menu.remove_css_class("keyboard");
                }
                if !item.has_focus() {
                    item.grab_focus();
                }
            }
        };
        motion.connect_enter(focus_item);
        motion.connect_motion(focus_item);
        button.add_controller(motion);
        let weak = Rc::downgrade(manager);
        let trigger = self.trigger.clone();
        button.connect_clicked(move |_| {
            if let Some(trigger) = trigger.upgrade() {
                trigger.popdown();
            }
            if let Some(manager) = weak.upgrade()
                && manager.unlocked.get()
            {
                action(&manager);
            }
        });
        self.list.append(&button);
        button
    }
}

pub(super) fn popup(trigger: &gtk::MenuButton, class: &str) -> gtk::Popover {
    let popover = gtk::Popover::builder()
        .has_arrow(false)
        .autohide(true)
        .position(gtk::PositionType::Bottom)
        .halign(gtk::Align::End)
        .build();
    popover.set_offset(0, 4);
    popover.add_css_class(class);
    trigger.set_popover(Some(&popover));
    popover
}
