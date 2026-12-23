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
    Import,

    Discard,
}

impl Confirmation {
    pub(super) fn labels(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::ClosePane => ("Close terminal pane", "unplug", "Disconnect"),
            Self::CloseTab => ("Close terminal tab", "unplug", "Disconnect"),
            Self::Exit => ("Exit SSH Manager", "unplug", "Disconnect All & Close"),
            Self::DeleteHost => ("Delete host", "server", "Delete host"),
            Self::RemoveReference => ("Remove SSH identity", "file-key", "Remove reference"),
            Self::ReplaceCredential => (
                "Replace saved credential",
                "key-round",
                "Replace credential",
            ),
            Self::Import => ("Confirm import", "file-input", "Replace"),

            Self::Discard => ("Unsaved changes", "pencil", "Discard"),
        }
    }
}

const CLEARANCE: i32 = 24;
const HEADER: i32 = 44;

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Confirmation,
    Form,
    Complex,
    Chooser,
}

impl Kind {
    fn width(self, parent: i32) -> i32 {
        let (min, max) = match self {
            Self::Confirmation => (360, 400),
            Self::Form => (440, 480),
            Self::Complex | Self::Chooser => (480, 560),
        };
        (if matches!(self, Self::Chooser) {
            parent
        } else {
            parent / 2
        })
        .clamp(min, max)
        .min((parent - 2 * CLEARANCE).max(1))
    }
}

pub(super) struct Dialog {
    pub panel: gtk::Box,
    pub cancel: gtk::Button,
    pub confirmation: bool,
    pub accept: gtk::Button,
}

impl Dialog {
    pub fn new(
        parent: &gtk::Overlay,
        body: &gtk::Box,
        title: &str,
        glyph: &'static str,
        submit: &str,
        kind: Kind,
    ) -> Self {
        let confirmation = matches!(kind, Kind::Confirmation);
        let panel = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .accessible_role(gtk::AccessibleRole::Dialog)
            .build();
        panel.add_css_class("ssh-dialog");
        panel.update_property(&[
            gtk::accessible::Property::Label(title),
            gtk::accessible::Property::Modal(true),
        ]);
        let header = segments::bar();
        header.set_height_request(HEADER);
        let heading = action_caption(glyph, title);
        heading.set_hexpand(true);
        if let Some(text) = heading.last_child().and_downcast::<gtk::Label>() {
            text.set_wrap(true);
            text.set_single_line_mode(false);
            text.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        }
        heading.add_css_class("ssh-dialog-heading");
        header.append(&heading);
        panel.append(&header);
        panel.append(&section_separator());

        body.add_css_class("ssh-dialog-body");
        body.set_spacing(12);
        let mut child = body.first_child();
        while let Some(widget) = child {
            if let Some(text) = widget.downcast_ref::<gtk::Label>() {
                text.set_wrap(true);
                text.set_wrap_mode(gtk::pango::WrapMode::WordChar);
            }
            child = widget.next_sibling();
        }
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(if matches!(kind, Kind::Chooser) {
                gtk::PolicyType::Automatic
            } else {
                gtk::PolicyType::Never
            })
            .propagate_natural_height(true)
            .child(body)
            .build();
        panel.append(&scroll);
        panel.append(&section_separator());
        let footer = segments::footer();
        footer.set_homogeneous(true);
        footer.add_css_class("ssh-dialog-footer");
        panel.set_overflow(gtk::Overflow::Hidden);
        let cancel = button("Cancel");
        cancel.add_css_class("flat");
        let accept = if confirmation {
            gtk::Button::with_label(submit)
        } else {
            button(submit)
        };
        let destructive = confirmation;
        accept.add_css_class(if destructive {
            "destructive-action"
        } else {
            "suggested-action"
        });
        cancel.set_hexpand(true);
        accept.set_hexpand(true);
        segments::append(&footer, &cancel);
        segments::trailing(&footer, &accept);
        panel.append(&footer);
        // Constrain only the viewport. GTK measures wrapped content at the
        // allocated width and keeps both action rows outside the scroll area.
        let fit = move |parent: &gtk::Overlay| {
            let width = kind.width(parent.width()) - 2 * segments::DIVIDER;
            let chrome = header.measure(gtk::Orientation::Vertical, width).1
                + footer.measure(gtk::Orientation::Vertical, width).1
                + 4 * segments::DIVIDER;
            scroll.set_width_request(width.max(1));
            scroll.set_max_content_height((parent.height() - 2 * CLEARANCE - chrome).max(1));
        };
        fit(parent);
        let weak = parent.downgrade();
        let last_size = std::cell::Cell::new((parent.width(), parent.height()));
        // Refit on compositor allocation changes, including split and fullscreen.
        if let Some(surface) = parent.native().and_then(|n| n.surface()) {
            let handler = surface.connect_layout(move |_, _, _| {
                if let Some(parent) = weak.upgrade() {
                    let size = (parent.width(), parent.height());
                    if last_size.replace(size) != size {
                        fit(&parent);
                    }
                }
            });
            let handler = std::cell::RefCell::new(Some(handler));
            panel.connect_unrealize(move |_| {
                if let Some(id) = handler.take() {
                    surface.disconnect(id);
                }
            });
        }
        let keys = gtk::EventControllerKey::new();
        let dismiss = cancel.downgrade();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape
                && let Some(cancel) = dismiss.upgrade()
            {
                cancel.emit_clicked();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        panel.add_controller(keys);
        Self {
            panel,
            cancel,
            accept,
            confirmation,
        }
    }
}

#[cfg(test)]
pub(super) fn test_title(panel: &gtk::Box) -> glib::GString {
    panel
        .first_child()
        .unwrap()
        .first_child()
        .unwrap()
        .last_child()
        .and_downcast::<gtk::Label>()
        .unwrap()
        .text()
}
