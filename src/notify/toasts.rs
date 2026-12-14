//! One frame clock for all popup cards. Layout changes retarget only the
//! affected translations. The layer keeps its old extent until motion settles.
use super::motion::{motion_enabled, smooth_out};
use gtk4::{cairo, glib, graphene, gsk, prelude::*, subclass::prelude::*};
use std::cell::{Cell, RefCell};

pub(super) const ENTER: i64 = 150_000;
const EXIT: i64 = 120_000;
const GAP: i32 = 8;
const SHIFT: i64 = 150_000;
const LIMIT: usize = 3;

pub(super) enum Admission {
    Available,
    Evict(u32),
    HistoryOnly,
}
const INSET: f64 = 6.;

// Newest first. Protect critical alerts before considering age.
fn victim(
    priorities: impl DoubleEndedIterator<Item = (u32, bool)>,
    incoming_critical: bool,
) -> Option<u32> {
    let mut oldest = None;
    for (id, critical) in priorities.rev() {
        oldest.get_or_insert(id);
        if !critical {
            return Some(id);
        }
    }
    oldest.filter(|_| incoming_critical)
}

#[derive(Clone, Copy)]
struct Tween {
    from: f64,
    to: f64,
    start: i64,
    duration: i64,
}

impl Tween {
    fn still(value: f64) -> Self {
        Self {
            from: value,
            to: value,
            start: 0,
            duration: 0,
        }
    }
    fn value(self, now: i64) -> f64 {
        if self.duration == 0 || now >= self.start + self.duration {
            return self.to;
        }
        let t = (now - self.start) as f64 / self.duration as f64;
        self.from + (self.to - self.from) * smooth_out(t)
    }
    fn retarget(&mut self, to: f64, now: i64, duration: i64) {
        if self.to != to {
            *self = Self {
                from: self.value(now),
                to,
                start: now,
                duration,
            };
        }
    }
}

struct Toast {
    id: u32,
    child: gtk4::Widget,
    reveal: Tween,
    critical: bool,
    y: Option<Tween>,
    height: Option<Tween>,
    depth: Tween,
    content: Tween,
}

mod imp {
    use super::*;
    #[derive(Default)]
    pub struct ToastStack {
        pub(super) rows: RefCell<Vec<Toast>>,
        pub(super) tick: RefCell<Option<gtk4::TickCallbackId>>,
        pub(super) extent: Cell<i32>,
        pub(super) finish_exit: Cell<Option<glib::SourceId>>,
        pub(super) expanded: Cell<bool>,
        pub(super) folding: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ToastStack {
        const NAME: &'static str = "ArchToastStack";
        type Type = super::ToastStack;
        type ParentType = gtk4::Widget;
    }
    impl ObjectImpl for ToastStack {
        fn dispose(&self) {
            if let Some(source) = self.finish_exit.take() {
                source.remove();
            }
            for row in self.rows.take() {
                row.child.unparent();
            }
        }
    }
    impl WidgetImpl for ToastStack {
        fn request_mode(&self) -> gtk4::SizeRequestMode {
            gtk4::SizeRequestMode::HeightForWidth
        }
        fn measure(&self, axis: gtk4::Orientation, size: i32) -> (i32, i32, i32, i32) {
            let rows = self.rows.borrow();
            if axis == gtk4::Orientation::Horizontal {
                let w = rows
                    .iter()
                    .map(|r| r.child.measure(axis, -1).0)
                    .max()
                    .unwrap_or(0);
                return (w, w, -1, -1);
            }
            let mut h = 0;
            for row in rows.iter().filter(|r| r.reveal.to == 1.) {
                if h > 0 {
                    h += GAP;
                }
                if h == 0 || self.expanded.get() {
                    h += row.child.measure(axis, size).1;
                }
            }
            let h = h.max(self.extent.get());
            (h, h, -1, -1)
        }
        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            let stack = self.obj();
            let now = stack.now();
            let animate = motion_enabled(&*stack);
            let folding = self.folding.replace(false);
            let duration = if !animate {
                0
            } else if folding {
                ENTER
            } else {
                SHIFT
            };
            let mut moved = false;
            let mut y = 0;
            let mut front = 0;
            let mut index = 0;
            let region = cairo::Region::create();
            for row in self.rows.borrow_mut().iter_mut() {
                let h = row
                    .child
                    .measure(gtk4::Orientation::Vertical, width)
                    .1
                    .max(1);
                let pos = row.y.get_or_insert_with(|| Tween::still(y as f64));
                let size = row.height.get_or_insert_with(|| Tween::still(h as f64));
                let visible = row.reveal.to == 1.;
                if visible {
                    if index == 0 {
                        front = h;
                    }
                    let behind = index > 0 && !self.expanded.get();
                    let target_h = if behind { front } else { h };
                    let depth = if behind { index as f64 } else { 0. };
                    // Demotion must not expose a previous footer in the lower strip.
                    if behind && !folding && row.content.to == 1. {
                        row.content = Tween::still(0.);
                    }
                    for (v, to) in [
                        (pos as &mut Tween, y as f64),
                        (size as &mut Tween, target_h as f64),
                        (&mut row.depth, depth),
                        (&mut row.content, if behind { 0. } else { 1. }),
                    ] {
                        if v.to != to {
                            moved |= animate;
                            v.retarget(to, now, duration);
                        }
                    }
                    y += GAP + if self.expanded.get() { h } else { 0 };
                    index += 1;
                }
                let depth = row.depth.value(now);
                let progress = row.reveal.value(now);
                let inset = depth * INSET;
                let x = (1. - progress) * width as f64 + inset;
                let top = pos.value(now);
                let w = (width as f64 - inset * 2.).max(1.);
                let shown_h = size.value(now);
                let transform = gsk::Transform::new()
                    .translate(&graphene::Point::new(x as f32, top as f32))
                    .scale(
                        (w / width.max(1) as f64) as f32,
                        (shown_h / h as f64) as f32,
                    );
                row.child.allocate(width, h, -1, Some(transform));
                row.child.set_opacity(progress * (1. - 0.095 * depth));
                // Fade only the face. The original CSS surface and rounded border
                // remain visible, with no text or actions in the exposed strip.
                let alpha = row.content.value(now);
                if let Some(face) = row.child.first_child() {
                    let mut part = face.first_child();
                    while let Some(widget) = part {
                        part = widget.next_sibling();
                        widget.set_opacity(alpha);
                    }
                }
                if visible && row.child.can_target() {
                    let _ = region.union_rectangle(&cairo::RectangleInt::new(
                        x.round() as i32,
                        top.round() as i32,
                        w.round() as i32,
                        shown_h.round() as i32,
                    ));
                }
            }
            if let Some(surface) = stack.native().and_then(|n| n.surface()) {
                if height > surface.height() {
                    let _ = region.union_rectangle(&cairo::RectangleInt::new(
                        0,
                        0,
                        surface.width(),
                        surface.height(),
                    ));
                }
                surface.set_input_region(&region);
            }
            if moved {
                self.extent.set(height);
                stack.run();
            }
        }
        fn snapshot(&self, snapshot: &gtk4::Snapshot) {
            for row in self.rows.borrow().iter().rev() {
                self.obj().snapshot_child(&row.child, snapshot);
            }
        }
    }
}

glib::wrapper! {
    pub struct ToastStack(ObjectSubclass<imp::ToastStack>)
        @extends gtk4::Widget, @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl ToastStack {
    pub fn new() -> Self {
        let stack: Self = glib::Object::new();
        stack.add_css_class("floating-notifications");
        stack.set_overflow(gtk4::Overflow::Hidden);
        stack
    }
    fn now(&self) -> i64 {
        self.frame_clock()
            .map_or_else(glib::monotonic_time, |c| c.frame_time())
    }
    pub fn ids(&self) -> Vec<u32> {
        self.imp()
            .rows
            .borrow()
            .iter()
            .filter(|r| r.reveal.to == 1.)
            .map(|r| r.id)
            .collect()
    }
    pub fn expanded(&self) -> bool {
        self.imp().expanded.get()
    }
    pub fn expand(&self, open: bool) {
        if self.imp().expanded.replace(open) == open {
            return;
        }
        self.imp().folding.set(true);
        self.reflow();
    }
    fn reflow(&self) {
        let mut front = true;
        for row in self.imp().rows.borrow().iter() {
            let active = row.reveal.to == 1.;
            row.child
                .set_can_target(active && (front || self.expanded()));
            if active {
                front = false;
            }
        }
        self.imp()
            .extent
            .set(if self.is_mapped() { self.height() } else { 0 });
        self.queue_resize();
        self.run();
        if let Some(source) = self.imp().finish_exit.take() {
            source.remove();
        }
        // Covered outputs can stop producing frame callbacks mid-exit. Release
        // the empty layer even then. Any new card cancels this one-shot.
        if front && self.running() {
            let weak = self.downgrade();
            let source = glib::timeout_add_local_once(
                std::time::Duration::from_micros(EXIT as u64 + 50_000),
                move || {
                    if let Some(stack) = weak.upgrade() {
                        stack.imp().finish_exit.take();
                        stack.settle();
                    }
                },
            );
            self.imp().finish_exit.set(Some(source));
        }
    }
    pub(super) fn admit(&self, critical: bool, protected: impl Fn(u32) -> bool) -> Admission {
        let rows = self.imp().rows.borrow();
        let live = rows.iter().filter(|r| r.reveal.to == 1.);
        if live.clone().count() < LIMIT {
            return Admission::Available;
        }
        victim(
            live.filter(|r| !protected(r.id))
                .map(|r| (r.id, r.critical)),
            critical,
        )
        .map_or(Admission::HistoryOnly, Admission::Evict)
    }
    pub fn priority(&self, id: u32, critical: bool) {
        if let Some(row) = self.imp().rows.borrow_mut().iter_mut().find(|r| r.id == id) {
            row.critical = critical;
        }
    }
    pub fn show_card(&self, id: u32, child: gtk4::Widget, critical: bool, pinned: Option<u32>) {
        let now = glib::monotonic_time();
        let mut rows = self.imp().rows.borrow_mut();
        // An outgoing card still counts against the physical layer limit.
        let previous = rows.iter().position(|r| r.id == id).map(|i| rows.remove(i));
        if rows.len() >= LIMIT {
            let index = rows
                .iter()
                .rposition(|r| r.reveal.to == 0.)
                .expect("evict before insert");
            rows.remove(index).child.unparent();
        }
        // Do not move the card beneath an active pointer or keyboard user.
        let index = pinned
            .and_then(|front| rows.iter().position(|r| r.id == front))
            .map_or(0, |i| i + 1);
        child.insert_before(self, rows.get(index).map(|r| &r.child));
        let mut row = if let Some(mut old) = previous {
            old.child.unparent();
            old.child = child;
            old.critical = critical;
            old
        } else {
            Toast {
                id,
                child,
                critical,
                reveal: Tween::still(0.),
                y: None,
                height: None,
                depth: Tween::still(0.),
                content: Tween::still(1.),
            }
        };
        row.reveal.retarget(1., now, ENTER);
        rows.insert(index, row);
        drop(rows);
        self.reflow();
    }
    pub fn dismiss(&self, id: u32) {
        let mut rows = self.imp().rows.borrow_mut();
        let Some(row) = rows.iter_mut().find(|r| r.id == id) else {
            return;
        };
        row.reveal.retarget(0., glib::monotonic_time(), EXIT);
        drop(rows);
        self.reflow();
    }
    fn run(&self) {
        let imp = self.imp();
        if !motion_enabled(self) {
            self.settle();
            return;
        }
        if self.running() {
            return;
        }
        let tick = self.add_tick_callback(|stack, clock| {
            let now = clock.frame_time();
            super::trace::mark("toast_frame", 0);
            stack.queue_allocate();
            let done = |v: Tween| now >= v.start + v.duration;
            if !motion_enabled(stack)
                || stack.imp().rows.borrow().iter().all(|r| {
                    done(r.reveal)
                        && r.y.is_none_or(done)
                        && r.height.is_none_or(done)
                        && done(r.depth)
                        && done(r.content)
                })
            {
                stack.imp().tick.take();
                let weak = stack.downgrade();
                glib::idle_add_local_once(move || {
                    if let Some(stack) = weak.upgrade()
                        && !stack.running()
                    {
                        stack.settle();
                    }
                });
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
        imp.tick.replace(Some(tick));
    }
    fn running(&self) -> bool {
        self.imp().tick.borrow().is_some()
    }
    fn settle(&self) {
        let imp = self.imp();
        if let Some(source) = imp.finish_exit.take() {
            source.remove();
        }
        if let Some(tick) = imp.tick.take() {
            tick.remove();
        }
        let mut rows = imp.rows.borrow_mut();
        rows.retain_mut(|row| {
            if row.reveal.to == 0. {
                row.child.unparent();
                return false;
            }
            row.reveal = Tween::still(1.);
            row.depth = Tween::still(row.depth.to);
            row.content = Tween::still(row.content.to);
            row.height = row.height.map(|v| Tween::still(v.to));
            row.y = row.y.map(|y| Tween::still(y.to));
            true
        });
        let empty = rows.is_empty();
        drop(rows);
        imp.extent.set(0);
        if empty && let Some(window) = self.root().and_downcast::<gtk4::Window>() {
            window.set_visible(false);
        }
        self.queue_resize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn evict_oldest_eligible_without_displacing_critical_alerts() {
        let mixed = [(5, false), (4, false), (3, true)];
        assert_eq!(victim(mixed.into_iter(), false), Some(4));
        let critical = [(5, true), (4, true), (3, true)];
        assert_eq!(victim(critical.into_iter(), false), None);
        assert_eq!(victim(critical.into_iter(), true), Some(3));
    }
    #[test]
    fn reversal_continues_at_the_visible_position_without_overshoot() {
        let mut tween = Tween::still(0.);
        tween.retarget(1., 0, ENTER);
        let partial = tween.value(35_000);
        assert!(partial > 0. && partial < 1.);
        tween.retarget(0., 35_000, EXIT);
        assert_eq!(tween.value(35_000), partial);
        let mut last = partial;
        for now in (35_000..=175_000).step_by(1000) {
            let value = tween.value(now);
            assert!((0.0..=last).contains(&value));
            last = value;
        }
        assert_eq!(last, 0.);
    }
}
