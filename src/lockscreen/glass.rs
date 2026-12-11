//! Blur the actual wallpaper render node inside the input's rounded boundary.
use gtk4::{gdk, glib, graphene, gsk, prelude::*, subclass::prelude::*};
use std::cell::Cell;
mod imp {
    use super::*;
    #[derive(Default)]
    pub struct Glass {
        pub root: glib::WeakRef<gtk4::Widget>,
        pub wallpaper: glib::WeakRef<gtk4::Picture>,
        pub focused: Cell<bool>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Glass {
        const NAME: &'static str = "ArchLockGlass";
        type Type = super::Glass;
        type ParentType = gtk4::Widget;
    }
    impl ObjectImpl for Glass {}
    impl WidgetImpl for Glass {
        fn snapshot(&self, snapshot: &gtk4::Snapshot) {
            let widget = self.obj();
            let rect = graphene::Rect::new(0., 0., widget.width() as f32, widget.height() as f32);
            let rounded = gsk::RoundedRect::from_rect(rect, 8.);
            snapshot.push_rounded_clip(&rounded);
            if let (Some(root), Some(picture)) = (self.root.upgrade(), self.wallpaper.upgrade())
                && let Some(origin) = widget.compute_point(&root, &graphene::Point::new(0., 0.))
            {
                snapshot.save();
                snapshot.translate(&graphene::Point::new(-origin.x(), -origin.y()));
                snapshot.push_blur(13.2);
                root.snapshot_child(&picture, snapshot);
                snapshot.pop();
                snapshot.restore();
            }
            let alpha = if self.focused.get() {
                160. / 255.
            } else {
                148. / 255.
            };
            snapshot.append_color(
                &gdk::RGBA::new(39. / 255., 41. / 255., 53. / 255., alpha),
                &rect,
            );
            snapshot.pop();
            snapshot.append_border(
                &rounded,
                &[1.; 4],
                &[gdk::RGBA::new(69. / 255., 73. / 255., 87. / 255., 1.); 4],
            );
        }
    }
}
glib::wrapper! { pub struct Glass(ObjectSubclass<imp::Glass>) @extends gtk4::Widget, @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget; }
impl Glass {
    pub fn new(root: &impl IsA<gtk4::Widget>, wallpaper: &gtk4::Picture) -> Self {
        let glass: Self = glib::Object::new();
        glass.imp().root.set(Some(root.as_ref()));
        glass.imp().wallpaper.set(Some(wallpaper));
        glass
    }
    pub fn focus(&self, focus: bool) {
        self.imp().focused.set(focus);
        self.queue_draw();
    }
}
