//! A 3:1 field pair that stacks when the smaller field would be cramped.
use super::*;
use gtk::subclass::prelude::*;

const GAP: i32 = 12;

fn columns(width: i32, first: i32, second: i32) -> Option<(i32, i32)> {
    let available = width - GAP;
    let narrow = available / 4;
    let wide = available - narrow;
    (narrow >= second.max(96) && wide >= first).then_some((wide, narrow))
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct FieldPair;

    #[glib::object_subclass]
    impl ObjectSubclass for FieldPair {
        const NAME: &'static str = "ArchSshFieldPair";
        type Type = super::FieldPair;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for FieldPair {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl FieldPair {
        fn fields(&self) -> (gtk::Widget, gtk::Widget) {
            let first = self.obj().first_child().unwrap();
            let second = first.next_sibling().unwrap();
            (first, second)
        }
    }

    impl WidgetImpl for FieldPair {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, axis: gtk::Orientation, width: i32) -> (i32, i32, i32, i32) {
            let (a, b) = self.fields();
            let (amin, anat, ..) = a.measure(gtk::Orientation::Horizontal, -1);
            let (bmin, bnat, ..) = b.measure(gtk::Orientation::Horizontal, -1);
            if axis == gtk::Orientation::Horizontal {
                return (amin.max(bmin), anat.max(3 * bnat) + GAP + bnat, -1, -1);
            }
            let (min, nat) = if let Some((left, right)) = columns(width, amin, bmin) {
                let (min_a, nat_a, ..) = a.measure(axis, left);
                let (min_b, nat_b, ..) = b.measure(axis, right);
                (min_a.max(min_b), nat_a.max(nat_b))
            } else {
                let (min_a, nat_a, ..) = a.measure(axis, width);
                let (min_b, nat_b, ..) = b.measure(axis, width);
                (min_a + GAP + min_b, nat_a + GAP + nat_b)
            };
            (min, nat, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            let (a, b) = self.fields();
            let min = |w: &gtk::Widget| w.measure(gtk::Orientation::Horizontal, -1).0;
            if let Some((left, right)) = columns(width, min(&a), min(&b)) {
                a.size_allocate(&gtk::Allocation::new(0, 0, left, height), -1);
                b.size_allocate(&gtk::Allocation::new(left + GAP, 0, right, height), -1);
            } else {
                let top = a.measure(gtk::Orientation::Vertical, width).0;
                a.size_allocate(&gtk::Allocation::new(0, 0, width, top), -1);
                b.size_allocate(
                    &gtk::Allocation::new(0, top + GAP, width, height - top - GAP),
                    -1,
                );
            }
        }
    }
}

glib::wrapper! {
    pub struct FieldPair(ObjectSubclass<imp::FieldPair>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

pub(super) fn field_pair(first: &gtk::Box, second: &gtk::Box) -> FieldPair {
    let pair: FieldPair = glib::Object::new();
    first.set_parent(&pair);
    second.set_parent(&pair);
    pair
}

#[test]
fn field_pair_respects_both_minimums_and_the_gap() {
    assert_eq!(columns(392, 120, 80), None);
    assert_eq!(columns(612, 120, 80), Some((450, 150)));
    assert_eq!(columns(612, 451, 80), None);
    assert_eq!(columns(612, 120, 151), None);
}
