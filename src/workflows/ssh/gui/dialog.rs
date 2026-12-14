//! Shared chrome for SSH Manager confirmations, credential prompts and choosers.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Confirmation {
    ClosePane,
    CloseTab,
    Exit,
    DeleteHost,
    RemoveReference,
    ReplaceCredential,
    Restore,
    Discard,
}

impl Confirmation {
    pub(super) fn labels(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::ClosePane => ("Close terminal pane", "unplug", "Disconnect"),
            Self::CloseTab => ("Close terminal tab", "unplug", "Disconnect"),
            Self::Exit => ("Exit SSH Manager", "unplug", "Disconnect All & Close"),
            Self::DeleteHost => ("Saved SSH host", "server", "Delete host"),
            Self::RemoveReference => ("SSH identity", "file-key", "Remove reference"),
            Self::ReplaceCredential => ("Saved credential", "key-round", "Replace credential"),
            Self::Restore => ("Encrypted SSH backup", "history", "Restore backup"),
            Self::Discard => ("Unsaved changes", "pencil", "Discard"),
        }
    }
}

pub(super) struct Dialog {
    pub window: gtk::Window,
    pub accept: gtk::Button,
}

impl Dialog {
    pub fn new(
        parent: &gtk::ApplicationWindow,
        body: &gtk::Box,
        title: &str,
        glyph: &'static str,
        submit: &str,
        confirmation: bool,
    ) -> Self {
        let window = gtk::Window::builder()
            .transient_for(parent)
            .destroy_with_parent(true)
            .modal(true)
            .decorated(false)
            .resizable(false)
            .title(title)
            .build();
        window.add_css_class("ssh-manager");
        window.add_css_class("ssh-dialog");
        let panel = gtk::Box::new(gtk::Orientation::Vertical, 0);
        panel.add_css_class("ssh-dialog-panel");
        let heading = action_caption(glyph, title);
        heading.add_css_class("ssh-dialog-heading");
        body.prepend(&heading);
        panel.append(body);
        panel.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        footer.add_css_class("ssh-dialog-footer");
        footer.set_halign(gtk::Align::End);
        let cancel = button("Cancel");
        let accept = if confirmation {
            gtk::Button::with_label(submit)
        } else {
            button(submit)
        };
        let destructive = confirmation || submit == "Restore backup";
        accept.add_css_class(if destructive {
            "destructive-action"
        } else {
            "suggested-action"
        });
        footer.append(&cancel);
        footer.append(&accept);
        panel.append(&footer);
        window.set_child(Some(&panel));
        if confirmation {
            window.set_default_widget(Some(&cancel));
            gtk::prelude::GtkWindowExt::set_focus(&window, Some(&cancel));
        }
        let weak = window.downgrade();
        cancel.connect_clicked(move |_| {
            if let Some(window) = weak.upgrade() {
                window.close();
            }
        });
        let keys = gtk::ShortcutController::new();
        keys.set_scope(gtk::ShortcutScope::Managed);
        keys.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("Escape"),
            Some(gtk::NamedAction::new("window.close")),
        ));
        window.add_controller(keys);
        Self { window, accept }
    }
}
