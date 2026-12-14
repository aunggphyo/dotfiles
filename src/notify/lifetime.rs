//! Per-presentation clock. All timestamps are GLib monotonic microseconds.
use gio::glib;
use gtk4::prelude::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

#[derive(Clone, Copy)]
pub(super) enum Pause {
    Pointer = 1,
    Focus = 2,
    Menu = 4,
    Expanded = 8,
}

#[derive(PartialEq, Debug, Clone, Copy)]
enum Phase {
    Entering,
    Visible,
    InteractionPaused,
    Expanded,
    Dismissing,
    Dismissed,
}

struct Clock {
    entered: i64,
    reasons: u8,
    remaining: Option<i64>,
    deadline: Option<i64>,
    closing: Option<Phase>,
}

impl Clock {
    fn new(now: i64) -> Self {
        Self {
            entered: now,
            reasons: 0,
            remaining: None,
            deadline: None,
            closing: None,
        }
    }
    fn phase(&self, now: i64) -> Phase {
        if let Some(p) = self.closing {
            p
        } else if self.reasons & Pause::Expanded as u8 != 0 {
            Phase::Expanded
        } else if self.reasons != 0 {
            Phase::InteractionPaused
        } else if now - self.entered < super::toasts::ENTER {
            Phase::Entering
        } else {
            Phase::Visible
        }
    }
    fn reset(&mut self, secs: Option<u32>, now: i64) {
        self.remaining = secs.map(|s| i64::from(s) * 1_000_000);
        self.resume(now);
    }
    fn resume(&mut self, now: i64) {
        self.deadline = self
            .remaining
            .filter(|_| self.reasons == 0 && self.closing.is_none())
            .map(|t| now + t);
    }
    fn set(&mut self, reason: Pause, on: bool, now: i64) {
        let bit = reason as u8;
        if self.closing.is_some() || (self.reasons & bit != 0) == on {
            return;
        }
        if on {
            if let Some(end) = self.deadline.take() {
                self.remaining = Some((end - now).max(0));
            }
            self.reasons |= bit;
        } else {
            self.reasons &= !bit;
            if matches!(reason, Pause::Expanded) {
                self.remaining = self.remaining.map(|t| t.max(1_000_000));
            }
            self.resume(now);
        }
    }
    fn due(&self, end: i64, now: i64) -> bool {
        self.deadline == Some(end)
            && now >= end
            && matches!(self.phase(now), Phase::Visible | Phase::Entering)
    }
}

pub(super) struct Timer {
    clock: RefCell<Clock>,
    source: Cell<Option<glib::SourceId>>,
    expire: Box<dyn Fn()>,
    menus: Cell<u32>,
}
impl Timer {
    pub fn new(expire: impl Fn() + 'static) -> Rc<Self> {
        Rc::new(Self {
            clock: RefCell::new(Clock::new(glib::monotonic_time())),
            source: Cell::new(None),
            expire: Box::new(expire),
            menus: Cell::new(0),
        })
    }
    pub fn reset(self: &Rc<Self>, secs: Option<u32>) {
        self.clock.borrow_mut().reset(secs, glib::monotonic_time());
        self.arm();
    }
    pub fn set(self: &Rc<Self>, reason: Pause, on: bool) {
        let mut clock = self.clock.borrow_mut();
        let old = clock.deadline;
        clock.set(reason, on, glib::monotonic_time());
        if old != clock.deadline {
            drop(clock);
            self.arm();
        }
    }
    pub fn interacting(&self) -> bool {
        self.clock.borrow().reasons & !(Pause::Expanded as u8) != 0
    }
    pub fn protected(&self) -> bool {
        let c = self.clock.borrow();
        c.reasons != 0 || c.remaining.is_none()
    }
    fn cancel(&self) {
        if let Some(source) = self.source.take() {
            source.remove();
        }
    }
    pub fn dismiss(&self) {
        self.cancel();
        let mut c = self.clock.borrow_mut();
        c.deadline = None;
        c.closing = Some(Phase::Dismissing);
    }
    fn arm(self: &Rc<Self>) {
        self.cancel();
        let Some(end) = self.clock.borrow().deadline else {
            return;
        };
        let weak = Rc::downgrade(self);
        let ms = ((end - glib::monotonic_time()).max(1) as u64).div_ceil(1000);
        self.source.set(Some(glib::timeout_add_local_once(
            Duration::from_millis(ms),
            move || {
                let Some(timer) = weak.upgrade() else { return };
                if timer.clock.borrow().deadline != Some(end) {
                    return;
                }
                timer.source.take();
                if timer.clock.borrow().due(end, glib::monotonic_time()) {
                    timer.dismiss();
                    (timer.expire)();
                } else {
                    timer.arm();
                }
            },
        )));
    }
    pub fn bind(self: &Rc<Self>, card: &gtk4::Widget, window: &gtk4::Window) {
        let motion = gtk4::EventControllerMotion::new();
        motion.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let timer = self.clone();
        motion.connect_contains_pointer_notify(move |m| {
            timer.set(Pause::Pointer, m.contains_pointer())
        });
        card.add_controller(motion);
        let focus = gtk4::EventControllerFocus::new();
        let timer = self.clone();
        // GTK preselects the first button even on a non-keyboard layer.
        // Only a window with real keyboard focus can pause its card.
        let owner = window.downgrade();
        focus.connect_contains_focus_notify(move |f| {
            timer.set(
                Pause::Focus,
                f.contains_focus() && owner.upgrade().is_some_and(|w| w.is_active()),
            )
        });
        let controller = focus.downgrade();
        let timer = self.clone();
        let handle = window.connect_is_active_notify(move |w| {
            timer.set(
                Pause::Focus,
                w.is_active() && controller.upgrade().is_some_and(|f| f.contains_focus()),
            );
        });
        let owner = window.downgrade();
        let handle = Cell::new(Some(handle));
        card.connect_destroy(move |_| {
            if let (Some(w), Some(id)) = (owner.upgrade(), handle.take()) {
                w.disconnect(id);
            }
        });
        card.add_controller(focus);
        let timer = self.clone();
        card.connect_unmap(move |_| {
            let mut c = timer.clock.borrow_mut();
            if c.closing.is_some() {
                c.closing = Some(Phase::Dismissed);
            }
        });
        self.watch_menus(card);
    }
    // Native context menus can be created lazily, including on replaced actions.
    fn watch_menus(self: &Rc<Self>, widget: &gtk4::Widget) {
        if widget.is::<gtk4::Popover>() {
            let timer = self.clone();
            let mapped = Rc::new(Cell::new(false));
            let active = mapped.clone();
            widget.connect_map(move |_| {
                if !active.replace(true) {
                    timer.menus.set(timer.menus.get() + 1);
                    timer.set(Pause::Menu, true);
                }
            });
            let timer = self.clone();
            widget.connect_unmap(move |_| {
                if mapped.replace(false) {
                    timer.menus.set(timer.menus.get() - 1);
                    timer.set(Pause::Menu, timer.menus.get() != 0);
                }
            });
            return;
        }
        // Only watch possible menu owners and the dynamically rebuilt footer.
        if !widget.is::<gtk4::Label>()
            && !widget.is::<gtk4::Button>()
            && !widget.is::<gtk4::MenuButton>()
            && !widget.has_css_class("notification-alt-actions")
            && !widget.has_css_class("notification-background")
        {
            let mut child = widget.first_child();
            while let Some(w) = child {
                child = w.next_sibling();
                self.watch_menus(&w);
            }
            return;
        }
        let children = widget.observe_children();
        let timer = self.clone();
        let added = move |model: &gio::ListModel, start: u32, _removed: u32, n: u32| {
            for i in start..start + n {
                if let Some(child) = model.item(i).and_downcast::<gtk4::Widget>() {
                    timer.watch_menus(&child);
                }
            }
        };
        added(&children, 0, 0, children.n_items());
        children.connect_items_changed(added);
        widget.connect_destroy(move |_| {
            let _ = &children;
        });
    }
}
impl Drop for Timer {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Pause::*;

    #[test]
    fn overlapping_reasons_and_stale_deadlines() {
        let mut c = Clock::new(0);
        c.reset(Some(3), 0);
        assert_eq!(c.phase(0), Phase::Entering);
        assert_eq!(c.phase(200_000), Phase::Visible);
        c.set(Pointer, true, 2_800_000);
        c.set(Pointer, true, 2_900_000);
        c.set(Focus, true, 3_000_000);
        c.set(Menu, true, 4_000_000);
        c.set(Pointer, false, 6_000_000);
        c.set(Focus, false, 7_000_000);
        assert_eq!(c.phase(7_000_000), Phase::InteractionPaused);
        assert!(!c.due(3_000_000, 7_000_000));
        c.set(Menu, false, 8_000_000);
        assert_eq!(c.deadline, Some(8_200_000));
        for i in 0..100 {
            c.set(Pointer, true, 8_000_000 + i * 2);
            c.set(Pointer, false, 8_000_001 + i * 2);
        }
        assert!(!c.due(8_200_000, 8_200_100));
        assert!(c.due(8_200_100, 8_200_100));
    }

    #[test]
    fn independent_collapse_grace_and_new_arrival() {
        for (secs, left) in [
            (Some(3), Some(1_000_000)),
            (Some(5), Some(2_100_000)),
            (None, None),
        ] {
            let mut c = Clock::new(0);
            c.reset(secs, 0);
            c.set(Expanded, true, 2_900_000);
            c.set(Pointer, true, 4_000_000);
            assert_eq!(c.phase(90_000_000), Phase::Expanded);
            c.set(Expanded, false, 90_000_000);
            assert_eq!(c.deadline, None);
            c.set(Pointer, false, 95_000_000);
            assert_eq!(c.deadline, left.map(|t| 95_000_000 + t));
        }
        let mut c = Clock::new(0);
        c.set(Expanded, true, 0);
        c.reset(Some(3), 0);
        assert_eq!(c.deadline, None);
        c.set(Expanded, false, 8_000_000);
        assert_eq!(c.deadline, Some(11_000_000));
    }

    #[test]
    fn glib_expiry_is_independent_and_cancelled_on_manual_close() {
        let context = glib::MainContext::default();
        let _guard = context.acquire().unwrap();
        let fired = Rc::new(Cell::new(0));
        let count = fired.clone();
        let osd = Timer::new(move || count.set(count.get() + 1));
        let card = Timer::new(|| panic!("paused or manually closed card expired"));
        card.reset(Some(1));
        card.set(Pause::Pointer, true);
        osd.reset(Some(1));
        context.block_on(glib::timeout_future(Duration::from_millis(1100)));
        assert_eq!(fired.get(), 1);
        card.dismiss();
        card.set(Pause::Pointer, false);
        assert!(card.source.take().is_none());
    }
}
