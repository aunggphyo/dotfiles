use super::{window::Manager, *};

pub(super) struct Unlock {
    pub root: gtk::Box,
    heading: gtk::Label,
    pub password: gtk::PasswordEntry,
    pub confirmation: gtk::PasswordEntry,
    confirmation_field: gtk::Box,
    submit: gtk::Button,
    error: gtk::Label,
}

impl Unlock {
    pub fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 10);
        root.set_halign(gtk::Align::Center);
        root.set_valign(gtk::Align::Center);
        root.set_width_request(304);
        root.add_css_class("ssh-unlock");
        let lock = outline("lock-keyhole", 26);
        lock.set_halign(gtk::Align::Center);
        lock.add_css_class("ssh-unlock-icon");
        root.append(&lock);
        let heading = gtk::Label::new(Some("Unlock vault"));
        heading.add_css_class("ssh-unlock-title");
        root.append(&heading);

        let fields = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let password = gtk::PasswordEntry::builder().show_peek_icon(true).build();
        fields.append(&field("Master password", &password));
        let confirmation = gtk::PasswordEntry::builder().show_peek_icon(true).build();
        let confirmation_field = field("Confirm master password", &confirmation);
        confirmation_field.set_visible(false);
        fields.append(&confirmation_field);

        let error = ellipsized("");
        error.set_width_chars(1);
        error.add_css_class("ssh-unlock-error");
        error.set_visible(true);
        fields.append(&error);
        root.append(&fields);

        let submit = button("Unlock");
        submit.add_css_class("suggested-action");
        root.append(&submit);
        let caption = muted("Local encrypted storage");
        caption.set_halign(gtk::Align::Center);
        root.append(&caption);
        let screen = Self {
            root,
            heading,
            password,
            confirmation,
            confirmation_field,
            submit,
            error,
        };
        screen.set_ready(false);
        screen
    }

    pub fn bind(&self, manager: &Rc<Manager>) {
        let weak = Rc::downgrade(manager);
        let submit = move || {
            if let Some(manager) = weak.upgrade() {
                manager.submit_unlock();
            }
        };
        self.submit.connect_clicked({
            let submit = submit.clone();
            move |_| submit()
        });
        self.password.connect_activate({
            let weak = Rc::downgrade(manager);
            let submit = submit.clone();
            move |_| {
                if let Some(manager) = weak.upgrade()
                    && !manager.vault_exists.get()
                    && manager.unlock_screen.confirmation.text().is_empty()
                {
                    manager.unlock_screen.confirmation.grab_focus();
                } else {
                    submit();
                }
            }
        });
        self.confirmation.connect_activate(move |_| submit());
        for entry in [&self.password, &self.confirmation] {
            let weak = Rc::downgrade(manager);
            entry.connect_changed(move |_| {
                if let Some(manager) = weak.upgrade()
                    && !manager.is_busy()
                {
                    manager.unlock_screen.message("");
                }
            });
        }
    }

    pub fn setup(&self, creating: bool) {
        self.heading.set_label(if creating {
            "Set up vault"
        } else {
            "Unlock vault"
        });
        if creating != self.confirmation_field.is_visible() {
            if creating {
                set_action_caption(&self.submit, "lock-keyhole", "Create vault");
            } else {
                set_action_caption(&self.submit, "lock-keyhole-open", "Unlock");
            }
        }
        self.confirmation_field.set_visible(creating);
    }

    pub fn set_ready(&self, ready: bool) {
        self.submit.set_sensitive(ready);
    }

    pub fn clear(&self) {
        self.password.set_text("");
        self.confirmation.set_text("");
        for field in [&self.password, &self.confirmation] {
            if let Some(text) = field.delegate().and_downcast::<gtk::Text>() {
                text.set_visibility(false);
            }
        }
    }

    pub fn message(&self, message: &str) {
        self.error.set_label(message);
        self.error
            .set_tooltip_text((!message.is_empty()).then_some(message));
    }
}
