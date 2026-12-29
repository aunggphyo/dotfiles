//! Shared hardware indicator and accessible pointer/keyboard control.
use gtk4::{gdk, glib, prelude::*};
use std::{cell::Cell, rc::Rc};

pub const SEGMENTS: u32 = 20;
pub const STEP: u32 = 5;

pub fn snap(value: f64, maximum: f64) -> u32 {
    (value.clamp(0.0, maximum) / f64::from(STEP)).round() as u32 * STEP
}

pub fn volume_class(level: u32, muted: bool) -> &'static str {
    match (muted, level) {
        (true, _) | (_, 0) => "volume-neutral",
        (_, 1..=30) => "volume-blue",
        (_, 31..=70) => "volume-green",
        (_, 71..=85) => "volume-amber",
        _ => "volume-red",
    }
}

pub fn clear_volume_style(widget: &impl IsA<gtk4::Widget>) {
    for class in [
        "volume-neutral",
        "volume-blue",
        "volume-green",
        "volume-amber",
        "volume-red",
    ] {
        widget.remove_css_class(class);
    }
}

pub fn style_volume(widget: &impl IsA<gtk4::Widget>, level: u32, muted: bool) {
    clear_volume_style(widget);
    widget.add_css_class(volume_class(level, muted));
    widget.queue_draw();
}

#[derive(Clone)]
pub struct SegmentedControl {
    pub widget: gtk4::DrawingArea,
    adjustment: gtk4::Adjustment,
    muted: Rc<Cell<bool>>,
}

impl std::ops::Deref for SegmentedControl {
    type Target = gtk4::Adjustment;
    fn deref(&self) -> &Self::Target {
        &self.adjustment
    }
}

impl SegmentedControl {
    pub fn new(interactive: bool, minimum: f64, maximum: f64) -> Self {
        Self::with_step(interactive, minimum, maximum, None)
    }

    pub fn stepped(minimum: f64, maximum: f64, step: f64) -> Self {
        Self::with_step(true, minimum, maximum, Some(step))
    }

    fn with_step(interactive: bool, minimum: f64, maximum: f64, step: Option<f64>) -> Self {
        let widget = gtk4::DrawingArea::new();
        widget.set_hexpand(true);
        widget.set_valign(gtk4::Align::Center);
        widget.set_content_width(77);
        widget.set_content_height(if interactive { 28 } else { 8 });
        widget.add_css_class("segmented-control");
        let adjustment = gtk4::Adjustment::new(
            minimum,
            minimum,
            maximum,
            step.unwrap_or(5.0),
            step.unwrap_or(5.0),
            0.0,
        );
        let muted = Rc::new(Cell::new(false));
        let state = adjustment.clone();
        let mute = muted.clone();
        widget.set_draw_func(move |area, cr, width, height| {
            // GTK named theme colors still require StyleContext lookup.
            #[allow(deprecated)]
            let track = area
                .style_context()
                .lookup_color("popup_hoverBorder")
                .unwrap_or(gdk::RGBA::new(0.22, 0.22, 0.23, 1.0));
            let fill = area.color();
            let segment_width =
                ((f64::from(width) - 3.0 * f64::from(SEGMENTS - 1)) / f64::from(SEGMENTS)).max(0.0);
            let y = (f64::from(height) - 8.0) / 2.0;
            for index in 0..SEGMENTS {
                let x = f64::from(index) * (segment_width + 3.0);
                let radius = 2.0_f64.min(segment_width / 2.0);
                cr.new_sub_path();
                for (cx, cy, start) in [
                    (x + segment_width - radius, y + radius, -90.0_f64),
                    (x + segment_width - radius, y + 8.0 - radius, 0.0),
                    (x + radius, y + 8.0 - radius, 90.0),
                    (x + radius, y + radius, 180.0),
                ] {
                    cr.arc(
                        cx,
                        cy,
                        radius,
                        start.to_radians(),
                        (start + 90.0).to_radians(),
                    );
                }
                cr.close_path();
                cr.set_source_rgba(
                    track.red().into(),
                    track.green().into(),
                    track.blue().into(),
                    track.alpha().into(),
                );
                let _ = cr.fill_preserve();
                let fraction = if mute.get() {
                    0.0
                } else {
                    let fraction = if step.is_some() {
                        (state.value() - state.lower()) / (state.upper() - state.lower())
                    } else {
                        state.value() / state.upper()
                    };
                    let filled = fraction * f64::from(SEGMENTS);
                    if interactive {
                        f64::from(u8::from(f64::from(index) < filled.round()))
                    } else {
                        (filled - f64::from(index)).clamp(0.0, 1.0)
                    }
                };
                let _ = cr.save();
                cr.clip();
                cr.rectangle(x, y, segment_width * fraction, 8.0);
                cr.set_source_rgba(
                    fill.red().into(),
                    fill.green().into(),
                    fill.blue().into(),
                    fill.alpha().into(),
                );
                let _ = cr.fill();
                let _ = cr.restore();
            }
        });
        let weak = widget.downgrade();
        adjustment.connect_value_changed(move |_| {
            if let Some(w) = weak.upgrade() {
                w.queue_draw();
            }
        });
        if interactive {
            widget.set_focusable(true);
            widget.set_accessible_role(gtk4::AccessibleRole::Slider);
            widget.update_property(&[
                gtk4::accessible::Property::ValueMin(minimum),
                gtk4::accessible::Property::ValueMax(maximum),
            ]);
            let weak = widget.downgrade();
            adjustment.connect_value_changed(move |a| {
                if let Some(w) = weak.upgrade() {
                    w.update_property(&[gtk4::accessible::Property::ValueNow(a.value())]);
                }
            });
            let drag = gtk4::GestureDrag::new();
            drag.set_button(1);
            let origin = Rc::new(Cell::new(0.0));
            let start = origin.clone();
            let a = adjustment.clone();
            let weak = widget.downgrade();
            drag.connect_drag_begin(move |_, x, _| {
                start.set(x);
                if let Some(w) = weak.upgrade() {
                    w.grab_focus();
                    drag_value(&a, x / f64::from(w.width().max(1)), step.is_some());
                }
            });
            let a = adjustment.clone();
            let weak = widget.downgrade();
            drag.connect_drag_update(move |_, dx, _| {
                if let Some(w) = weak.upgrade() {
                    drag_value(
                        &a,
                        (origin.get() + dx) / f64::from(w.width().max(1)),
                        step.is_some(),
                    );
                }
            });
            widget.add_controller(drag);
            let keys = gtk4::EventControllerKey::new();
            let a = adjustment.clone();
            keys.connect_key_pressed(move |_, key, _, _| {
                let value = match key {
                    gdk::Key::Left | gdk::Key::Down => arrow_value(&a, false, step.is_some()),
                    gdk::Key::Right | gdk::Key::Up => arrow_value(&a, true, step.is_some()),
                    gdk::Key::Home => a.lower(),
                    gdk::Key::End => a.upper(),
                    _ => return glib::Propagation::Proceed,
                };
                a.set_value(value);
                glib::Propagation::Stop
            });
            widget.add_controller(keys);
            let scroll = gtk4::EventControllerScroll::new(
                gtk4::EventControllerScrollFlags::VERTICAL
                    | gtk4::EventControllerScrollFlags::DISCRETE,
            );
            let a = adjustment.clone();
            scroll.connect_scroll(move |_, _, dy| {
                if dy != 0.0 {
                    a.set_value(arrow_value(&a, dy < 0.0, step.is_some()));
                }
                glib::Propagation::Stop
            });
            widget.add_controller(scroll);
        }
        Self {
            widget,
            adjustment,
            muted,
        }
    }

    pub fn set_muted(&self, muted: bool) {
        self.muted.set(muted);
        self.widget.queue_draw();
    }
}

fn drag_value(a: &gtk4::Adjustment, fraction: f64, custom: bool) {
    let value = if custom {
        let range = a.upper() - a.lower();
        let step = a.step_increment();
        a.lower() + (fraction.clamp(0.0, 1.0) * range / step).round() * step
    } else {
        f64::from(snap(fraction * a.upper(), a.upper()))
    };
    a.set_value(value);
}

fn arrow_value(a: &gtk4::Adjustment, increase: bool, custom: bool) -> f64 {
    if custom {
        a.value() + a.step_increment() * if increase { 1.0 } else { -1.0 }
    } else {
        f64::from(crate::devices::controls::stepped_level(
            a.value() as u32,
            increase,
            a.upper() as u32,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires a graphical GTK session"]
    fn gtk_pointer_drag_scroll_and_external_values() {
        gtk4::init().unwrap();
        let control = SegmentedControl::new(true, 0.0, 100.0);
        control.widget.allocate(240, 28, -1, None);
        control.set_value(42.0);
        assert_eq!(control.value(), 42.0); // external values are never snapped
        let controllers = control.widget.observe_controllers();
        for i in 0..controllers.n_items() {
            let object = controllers.item(i).unwrap();
            if let Ok(drag) = object.clone().downcast::<gtk4::GestureDrag>() {
                drag.emit_by_name::<()>("drag-begin", &[&0.0_f64, &14.0_f64]);
                assert_eq!(control.value(), 0.0);
                drag.emit_by_name::<()>("drag-update", &[&100.0_f64, &0.0_f64]);
                assert_eq!(control.value(), 40.0);
                drag.emit_by_name::<()>("drag-update", &[&240.0_f64, &0.0_f64]);
                assert_eq!(control.value(), 100.0);
                drag.emit_by_name::<()>("drag-update", &[&300.0_f64, &0.0_f64]);
                assert_eq!(control.value(), 100.0);
            }
            if let Ok(scroll) = object.downcast::<gtk4::EventControllerScroll>() {
                control.set_value(42.0);
                scroll.emit_by_name::<bool>("scroll", &[&0.0_f64, &-1.0_f64]);
                assert_eq!(control.value(), 45.0);
                scroll.emit_by_name::<bool>("scroll", &[&0.0_f64, &1.0_f64]);
                assert_eq!(control.value(), 40.0);
            }
        }
        control.set_value(42.0);
        control.set_muted(true);
        assert_eq!(control.value(), 42.0);
        control.set_muted(false);
        assert_eq!(control.value(), 42.0);
        let boosted = SegmentedControl::new(true, 0.0, 150.0);
        boosted.widget.allocate(240, 28, -1, None);
        boosted.set_value(123.0);
        assert_eq!(boosted.value(), 123.0);
        let controllers = boosted.widget.observe_controllers();
        for i in 0..controllers.n_items() {
            if let Ok(drag) = controllers.item(i).unwrap().downcast::<gtk4::GestureDrag>() {
                drag.emit_by_name::<()>("drag-begin", &[&120.0_f64, &14.0_f64]);
                assert_eq!(boosted.value(), 75.0);
                drag.emit_by_name::<()>("drag-update", &[&120.0_f64, &0.0_f64]);
                assert_eq!(boosted.value(), 150.0);
            }
        }
    }

    #[test]
    fn thresholds_and_pointer_grid() {
        for (level, class) in [
            (0, "neutral"),
            (1, "blue"),
            (30, "blue"),
            (31, "green"),
            (70, "green"),
            (71, "amber"),
            (85, "amber"),
            (86, "red"),
            (100, "red"),
        ] {
            assert_eq!(volume_class(level, false), format!("volume-{class}"));
            assert_eq!(volume_class(level, true), "volume-neutral");
        }
        for value in 0..=1000 {
            let snapped = snap(f64::from(value) / 10.0, 100.0);
            assert!(snapped <= 100 && snapped.is_multiple_of(5));
        }
        assert_eq!(snap(-10.0, 100.0), 0);
        assert_eq!(snap(110.0, 100.0), 100);
        assert_eq!(snap(42.0, 100.0), 40);
        assert_eq!(snap(43.0, 100.0), 45);
        assert_eq!(snap(147.0, 150.0), 145);
        assert_eq!(snap(149.0, 150.0), 150);
        assert_eq!(snap(200.0, 150.0), 150);
    }
}
