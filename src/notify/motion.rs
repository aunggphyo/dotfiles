//! Frame-clock motion for GTK layer surfaces and in-surface menus.
use super::trace;
use gtk4::{cairo, glib, graphene, gsk, prelude::*, subclass::prelude::*};
use gtk4_layer_shell::{KeyboardMode, LayerShell};
use std::{cell::Cell, sync::LazyLock};

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Tokens {
    popup_enter: i64,
    popup_exit: i64,
    pub popup_enter_offset: i32,
    popup_exit_offset: i32,
    dropdown_enter: i64,
    dropdown_exit: i64,
    dropdown_offset: i32,
    pub content: u32,
}

pub(super) static TOKENS: LazyLock<Tokens> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../.config/quickshell/shared/popup_motion.json"
    ))
    .expect("bundled popup motion tokens")
});

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct MotionBin {
        pub active: Cell<bool>,
        pub passive: Cell<bool>,
        pub revision: Cell<u64>,
        pub tick: Cell<Option<gtk4::TickCallbackId>>,
        pub offset: Cell<f32>,
        pub inset: Cell<i32>,
        pub bottom: Cell<bool>,
        pub height: Cell<Option<i32>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MotionBin {
        const NAME: &'static str = "ArchPopupMotionBin";
        type Type = super::MotionBin;
        type ParentType = gtk4::Widget;
    }

    impl ObjectImpl for MotionBin {
        fn dispose(&self) {
            if let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for MotionBin {
        fn request_mode(&self) -> gtk4::SizeRequestMode {
            self.obj()
                .first_child()
                .map_or(gtk4::SizeRequestMode::ConstantSize, |child| {
                    child.request_mode()
                })
        }

        fn measure(&self, orientation: gtk4::Orientation, size: i32) -> (i32, i32, i32, i32) {
            if orientation == gtk4::Orientation::Vertical
                && let Some(height) = self.height.get()
            {
                return (height, height, -1, -1);
            }
            let inset = self.inset.get();
            let available = if orientation == gtk4::Orientation::Horizontal && size >= 0 {
                (size - inset).max(0)
            } else {
                size
            };
            let Some(child) = self.obj().first_child() else {
                return (0, 0, -1, -1);
            };
            let (min, natural, _, _) = child.measure(orientation, available);
            let pad = if orientation == gtk4::Orientation::Vertical {
                inset
            } else {
                0
            };
            (min + pad, natural + pad, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            if let Some(child) = self.obj().first_child() {
                let inset = self.inset.get();
                let base = if self.bottom.get() { 0 } else { inset };
                let transform = gsk::Transform::new()
                    .translate(&graphene::Point::new(0., base as f32 + self.offset.get()));
                child.allocate(width, (height - inset).max(0), baseline, Some(transform));
                // Also cover content-driven changes and instant (reduced-motion) opens.
                if let Some(window) = self.obj().parent().and_downcast::<gtk4::Window>() {
                    self.obj().update_input(&window);
                }
            }
        }

        fn snapshot(&self, snapshot: &gtk4::Snapshot) {
            let obj = self.obj();
            if let Some(child) = obj.first_child() {
                obj.snapshot_child(&child, snapshot);
            }
        }
    }
}

glib::wrapper! {
    pub struct MotionBin(ObjectSubclass<imp::MotionBin>)
        @extends gtk4::Widget, @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl MotionBin {
    pub fn new(child: &impl IsA<gtk4::Widget>) -> Self {
        let bin: Self = glib::Object::new();
        child.set_parent(&bin);
        bin
    }

    pub fn opened(&self) -> bool {
        self.imp().active.get()
    }

    pub fn popup(&self, window: &gtk4::Window, open: bool, bottom: bool) {
        if open == self.opened() {
            return;
        }
        self.imp().inset.set(TOKENS.popup_enter_offset);
        window.set_keyboard_mode(if open {
            KeyboardMode::Exclusive
        } else {
            KeyboardMode::None
        });
        self.animate(open, bottom, Some(window));
    }

    pub fn dropdown(&self, open: bool, above: bool) {
        if open != self.opened() {
            self.animate(open, above, None);
        }
    }

    // Unanchored, click-through feedback never acquires a keyboard grab.
    pub fn osd(&self, window: &gtk4::Window, open: bool) {
        self.imp().passive.set(true);
        if open != self.opened() {
            self.animate(open, false, Some(window));
        }
    }

    pub fn resize_dropdown(&self, height: i32, edge: i32, above: bool) {
        self.set_margin_top(if above { edge - height } else { edge });
        if self.imp().height.replace(Some(height)) != Some(height) {
            self.queue_resize();
        }
    }

    fn cancel(&self) -> u64 {
        let imp = self.imp();
        if let Some(tick) = imp.tick.take() {
            tick.remove();
        }
        // Invalidate any unmap already queued for the end of this frame.
        let revision = imp.revision.get().wrapping_add(1);
        imp.revision.set(revision);
        revision
    }

    pub fn reset_dropdown(&self) {
        let imp = self.imp();
        imp.active.set(false);
        self.cancel();
        self.set_visible(false);
    }

    pub fn card_bounds(&self, target: &impl IsA<gtk4::Widget>) -> Option<graphene::Rect> {
        self.first_child()?.compute_bounds(target)
    }

    fn animate(&self, open: bool, bottom: bool, window: Option<&gtk4::Window>) {
        let imp = self.imp();
        imp.active.set(open);
        imp.bottom.set(bottom);
        let revision = self.cancel();
        let direction = if bottom { 1. } else { -1. };
        let (duration, enter, exit) = if imp.passive.get() {
            (if open { 80 } else { 100 }, 0, 0)
        } else {
            match (window.is_some(), open) {
                (true, true) => (TOKENS.popup_enter, TOKENS.popup_enter_offset, 0),
                (true, false) => (TOKENS.popup_exit, 0, TOKENS.popup_exit_offset),
                (false, true) => (TOKENS.dropdown_enter, TOKENS.dropdown_offset, 0),
                (false, false) => (TOKENS.dropdown_exit, 0, TOKENS.dropdown_offset),
            }
        };
        let translate = window.is_none() || imp.inset.get() > 0;
        if open && !self.is_mapped() {
            self.set_opacity(0.);
            imp.offset.set(if translate {
                direction * enter as f32
            } else {
                0.
            });
        }
        self.set_can_target(open && !imp.passive.get());
        if let Some(child) = self.first_child() {
            child.set_can_target(open && !imp.passive.get());
        }
        if let Some(window) = window {
            if open {
                window.present();
            }
            self.update_input(window);
        } else if open {
            self.set_visible(true);
        }
        self.queue_allocate();

        let end_alpha = if open { 1. } else { 0. };
        let end_offset = if translate {
            direction * exit as f32
        } else {
            0.
        };
        let start_alpha = self.opacity();
        let animate = start_alpha != end_alpha && motion_enabled(self) && self.is_mapped();
        if !animate {
            self.finish(window, open, end_alpha, end_offset);
            return;
        }

        let start_offset = imp.offset.get();
        let duration_us = duration as f64 * 1000. * (end_alpha - start_alpha).abs();
        let requested = glib::monotonic_time();
        let start = Cell::new(None);
        let window = window.map(ObjectExt::downgrade);
        let tick = self.add_tick_callback(move |bin, clock| {
            if bin.imp().revision.get() != revision {
                return glib::ControlFlow::Break;
            }
            let window = window.as_ref().and_then(glib::WeakRef::upgrade);
            // Count time already spent waiting for the first drawable tick.
            // Keep the passive OSD's original frame-relative timeline.
            let now = if bin.imp().passive.get() {
                clock.frame_time()
            } else {
                clock.frame_time().max(glib::monotonic_time())
            };
            if bin.imp().passive.get() {
                trace::mark("osd_frame", 0);
            }
            let first = start.get().unwrap_or(if bin.imp().passive.get() {
                now
            } else {
                requested
            });
            start.set(Some(first));
            let t =
                if COMPOSITOR_MOTION.get() && WidgetExt::settings(bin).is_gtk_enable_animations() {
                    ((now - first) as f64 / duration_us).clamp(0., 1.)
                } else {
                    1.
                };
            let eased = if bin.imp().passive.get() {
                smooth_out(t)
            } else if open {
                1. - (1. - t).powi(3)
            } else {
                t.powi(3)
            };
            bin.set_opacity(start_alpha + (end_alpha - start_alpha) * eased);
            if translate {
                bin.imp()
                    .offset
                    .set(start_offset + (end_offset - start_offset) * eased as f32);
                bin.queue_allocate();
            }
            if t == 1. {
                bin.imp().tick.take();
                if open {
                    bin.finish(window.as_ref(), true, end_alpha, end_offset);
                } else {
                    // Unmapping in the frame-clock update phase can stop
                    // GDK's clock while it is still preparing this frame.
                    let bin = bin.downgrade();
                    let window = window.as_ref().map(ObjectExt::downgrade);
                    glib::idle_add_local_once(move || {
                        if let Some(bin) = bin.upgrade()
                            && bin.imp().revision.get() == revision
                        {
                            let window = window.as_ref().and_then(glib::WeakRef::upgrade);
                            bin.finish(window.as_ref(), false, end_alpha, end_offset);
                        }
                    });
                }
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
        imp.tick.set(Some(tick));
    }

    fn finish(&self, window: Option<&gtk4::Window>, open: bool, alpha: f64, offset: f32) {
        self.set_opacity(alpha);
        self.imp().offset.set(offset);
        self.queue_allocate();
        if let Some(window) = window {
            self.update_input(window);
            if !open {
                window.set_visible(false);
            }
        } else if !open {
            self.set_visible(false);
        }
        trace::mark(
            if open {
                "popup-animation-open"
            } else {
                "popup-animation-close"
            },
            0,
        );
    }

    fn update_input(&self, window: &gtk4::Window) {
        if let Some(surface) = window.surface() {
            let imp = self.imp();
            let inset = imp.inset.get();
            let base = if imp.bottom.get() { 0 } else { inset };
            let y = base + imp.offset.get().round() as i32;
            let width = surface.width();
            let height = surface.height();
            let region = if self.opened() && !imp.passive.get() {
                cairo::Region::create_rectangle(&cairo::RectangleInt::new(
                    0,
                    y,
                    width,
                    (height - inset).max(0),
                ))
            } else {
                cairo::Region::create()
            };
            surface.set_input_region(&region);
        }
    }
}

thread_local! {
    static COMPOSITOR_MOTION: Cell<bool> = const { Cell::new(true) };
}

// Share Quick Settings' existing Hyprland subscription. Never query from a tick.
pub(super) async fn refresh_preference() {
    if let Ok(Some(option)) = gio::spawn_blocking(|| {
        crate::workflows::runtime::request("j/getoption animations:enabled").ok()
    })
    .await
        && let Some(enabled) = option["bool"].as_bool()
    {
        COMPOSITOR_MOTION.set(enabled);
    }
}

pub(super) fn motion_enabled(widget: &impl IsA<gtk4::Widget>) -> bool {
    COMPOSITOR_MOTION.get()
        && WidgetExt::settings(widget).is_gtk_enable_animations()
        && std::env::var_os("ARCH_REDUCED_MOTION").as_deref() != Some("1".as_ref())
}

/// A full-output click target must never acquire a GTK titlebar or CSD shadow.
/// Keep the clear buffer so Wayland maps the surface and delivers outside clicks.
pub(super) fn input_backdrop(
    namespace: &str,
    monitor: &gtk4::gdk::Monitor,
    layer: gtk4_layer_shell::Layer,
) -> (gtk4::Window, gtk4::DrawingArea) {
    use gtk4_layer_shell::Edge;
    let window = gtk4::Window::builder().decorated(false).build();
    window.add_css_class("arch-notify-backdrop");
    window.init_layer_shell();
    window.set_namespace(Some(namespace));
    window.set_monitor(Some(monitor));
    window.set_layer(layer);
    window.set_exclusive_zone(0);
    window.set_keyboard_mode(KeyboardMode::None);
    for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
        window.set_anchor(edge, true);
    }
    let surface = gtk4::DrawingArea::new();
    surface.set_draw_func(|_, cr, _, _| {
        cr.set_operator(cairo::Operator::Clear);
        let _ = cr.paint();
    });
    window.set_child(Some(&surface));
    (window, surface)
}

// Move the backdrop's input region in the same dispatch as the panel. Keep the
// layer mapped through the exit so reversing the fade preserves its stacking.
pub(super) fn backdrop_input(window: &gtk4::Window, enabled: bool) {
    if let Some(surface) = window.surface() {
        let region = if enabled {
            cairo::Region::create_rectangle(&cairo::RectangleInt::new(
                0,
                0,
                surface.width(),
                surface.height(),
            ))
        } else {
            cairo::Region::create()
        };
        surface.set_input_region(&region);
    }
}

// Transitions.dev toast / position easing, cubic-bezier(.22, 1, .36, 1).
// Invert the monotonic x curve before evaluating the y coordinate.
pub(super) fn smooth_out(x: f64) -> f64 {
    if x <= 0. || x >= 1. {
        return x.clamp(0., 1.);
    }
    let mut u = x;
    for _ in 0..5 {
        let error = ((0.58 * u - 0.24) * u + 0.66) * u - x;
        u -= error / ((1.74 * u - 0.48) * u + 0.66);
    }
    1. - (1. - u).powi(3)
}
