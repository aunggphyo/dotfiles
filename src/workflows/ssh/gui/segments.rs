//! Contiguous actions. Each segment owns only the edge facing the rest
//! of the row, so hiding an action also removes its divider.
use super::*;

pub(super) const RAIL: i32 = 42;
pub(super) const DIVIDER: i32 = 1;

pub(super) fn bar() -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    row.add_css_class("ssh-bar");
    row
}

pub(super) fn footer() -> gtk::Box {
    let row = bar();
    row.add_css_class("ssh-footer");
    row
}

pub(super) fn leading(row: &gtk::Box, action: &impl IsA<gtk::Widget>) {
    action.add_css_class("ssh-leading");
    append(row, action);
}

pub(super) fn trailing(row: &gtk::Box, action: &impl IsA<gtk::Widget>) {
    action.add_css_class("ssh-trailing");
    append(row, action);
}

pub(super) fn append(row: &gtk::Box, action: &impl IsA<gtk::Widget>) {
    action.add_css_class("ssh-segment");
    action.set_valign(gtk::Align::Fill);
    row.append(action);
}
