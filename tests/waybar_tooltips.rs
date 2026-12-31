//! Compiled separately with rustc --test src/waybar/native/waybar_tooltips.rs (GTK 3 only).
use super::*;

#[test]
fn gtk_tooltips_preserve_popup_lifecycle() {
    // SAFETY: this is the only test, all GTK work runs on this test's thread.
    unsafe {
        gtk_init(null_mut(), null_mut());
        gtk_module_init(null_mut(), null_mut());
        let window = gtk_offscreen_window_new();
        let row = gtk_box_new(0, 0);
        gtk_container_add(window, row);
        let mut labels = Vec::new();
        for (index, module) in MODULES.iter().enumerate() {
            let input = gtk_event_box_new();
            let label = gtk_label_new(c"module".as_ptr());
            let name = CString::new(*module).unwrap();
            gtk_widget_set_name(label, name.as_ptr());
            gtk_widget_set_tooltip_text(label, c"unchanged content".as_ptr());
            if index == 3 {
                gtk_widget_set_has_tooltip(label, 0);
            }
            gtk_container_add(input, label);
            gtk_container_add(row, input);
            labels.push(label);
        }
        gtk_widget_show_all(window);
        assert_eq!(tips().len(), MODULES.len());
        // Reinitialization and repeated map scans must not duplicate callbacks.
        gtk_module_init(null_mut(), null_mut());
        scan(window, null_mut());
        assert_eq!(tips().len(), MODULES.len());
        for (index, (&label, module)) in labels.iter().zip(MODULES).enumerate() {
            let tip = tips().into_iter().find(|tip| tip.widget == label).unwrap();
            if tip.surface_only() {
                let token = acquire(":test".into(), module.into());
                let open = || {
                    gtk_style_context_has_class(
                        gtk_widget_get_style_context(label),
                        c"popup-open".as_ptr(),
                    ) != 0
                };
                assert!(open());
                assert_eq!(gtk_widget_get_has_tooltip(label), 1);
                release(":test", token);
                assert!(!open());
                continue;
            }
            let calendar_open = || {
                gtk_style_context_has_class(
                    gtk_widget_get_style_context(label),
                    c"calendar-open".as_ptr(),
                ) != 0
            };
            assert!(!calendar_open());
            for _ in 0..50 {
                let first = acquire(":test".into(), module.into());
                assert_eq!(calendar_open(), module == "clock");
                assert_eq!(
                    gtk_style_context_has_class(
                        gtk_widget_get_style_context(label),
                        c"popup-open".as_ptr()
                    ) != 0,
                    module != "clock"
                );
                assert_eq!(gtk_widget_get_has_tooltip(label), 0);
                if index != 3 {
                    // Frequent Waybar updates cannot re-enable a held tooltip.
                    gtk_widget_set_has_tooltip(label, 1);
                    assert_eq!(gtk_widget_get_has_tooltip(label), 0);
                }
                tip.crossing(ENTER, NORMAL);
                tip.motion();
                assert_eq!(gtk_widget_get_has_tooltip(label), 0);
                let second = acquire(":test2".into(), module.into());
                release(":test", first);
                assert_eq!(calendar_open(), module == "clock");
                assert!(held(module));
                release(":wrong-owner", second);
                assert!(held(module));
                release(":test2", second);
                assert!(!held(module));
                assert!(!calendar_open());
                assert_eq!(gtk_widget_get_has_tooltip(label), 0);
                assert!(tip.fresh.get());
                // A synthetic enter on popup closure must not resurrect a tip.
                tip.crossing(ENTER, NORMAL);
                assert_eq!(gtk_widget_get_has_tooltip(label), 0);
                tip.motion();
                assert_eq!(gtk_widget_get_has_tooltip(label) != 0, index != 3);
                let content = gtk_widget_get_tooltip_text(label);
                assert_eq!(CStr::from_ptr(content), c"unchanged content");
                g_free(content.cast());
            }
            if module == "clock" {
                acquire(":calendar".into(), module.into());
                owner_gone(":calendar");
                assert!(!calendar_open());
            }
        }
        acquire(":gone".into(), MODULES[0].into());
        acquire(":gone".into(), MODULES[2].into());
        owner_gone(":gone");
        assert!(!held(MODULES[0]));
        assert!(!held(MODULES[2]));
        assert_eq!(gtk_widget_get_has_tooltip(labels[0]), 0);
        // A different owner cannot accidentally re-use an active token on wrap.
        STATE.with(|state| state.borrow_mut().serial = u32::MAX);
        let token = acquire(":wrap".into(), MODULES[0].into());
        assert_ne!(token, 0);
        owner_gone(":wrap");
        let has_class = |widget, name: &CStr| {
            gtk_style_context_has_class(gtk_widget_get_style_context(widget), name.as_ptr()) != 0
        };
        // Use the same GTK thread as the tooltip test.
        for name in [c"window", c"connectivity", c"controls", c"status"] {
            let wrapper = gtk_event_box_new();
            let group = gtk_box_new(0, 0);
            gtk_widget_set_name(group, name.as_ptr());
            gtk_container_add(row, wrapper);
            gtk_container_add(wrapper, group);
            let first = gtk_label_new(c"title".as_ptr());
            gtk_container_add(group, first);
            let second = gtk_event_box_new();
            gtk_container_add(group, second);
            gtk_widget_show_all(wrapper);
            scan(wrapper, null_mut());
            assert!(!has_class(group, c"standalone"));
            gtk_widget_set_state_flags(first, PRELIGHT, 0);
            assert!(!has_class(group, c"item-hover"));
            gtk_widget_unset_state_flags(first, PRELIGHT);
            assert_eq!(gtk_widget_get_visible(wrapper), 1);
            if name == c"window" {
                for blank in [c"", c" \t　"] {
                    gtk_label_set_text(first, blank.as_ptr());
                    assert_eq!(gtk_widget_get_visible(wrapper), 0);
                    gtk_label_set_text(first, c"Title".as_ptr());
                    assert_eq!(gtk_widget_get_visible(wrapper), 1);
                }
            } else {
                gtk_widget_set_visible(first, 0);
                assert_eq!(gtk_widget_get_visible(wrapper), 1);
                gtk_widget_set_visible(second, 0);
                assert_eq!(gtk_widget_get_visible(wrapper), 0);
                gtk_widget_set_visible(first, 1);
                assert_eq!(gtk_widget_get_visible(wrapper), 1);
            }
        }
        // A grouped title needs normalized metrics before the first map.
        // Hiding its input box must also hide the outer group.
        let wrapper = gtk_event_box_new();
        let controls = gtk_box_new(0, 0);
        gtk_widget_set_name(controls, c"controls".as_ptr());
        gtk_container_add(wrapper, controls);
        let input = gtk_event_box_new();
        gtk_container_add(controls, input);
        let title_box = gtk_box_new(0, 0);
        gtk_widget_set_name(title_box, c"window".as_ptr());
        gtk_container_add(input, title_box);
        let title = gtk_label_new(c"မြှင့်တင်ခြင်း".as_ptr());
        gtk_container_add(title_box, title);
        assert!(gtk_label_get_attributes(title).is_null());
        gtk_container_add(row, wrapper);
        assert!(!gtk_label_get_attributes(title).is_null());
        gtk_widget_show_all(wrapper);
        for blank in [c"", c"　"] {
            gtk_label_set_text(title, blank.as_ptr());
            assert_eq!(gtk_widget_get_visible(input), 0);
            assert_eq!(gtk_widget_get_visible(wrapper), 0);
            gtk_label_set_text(title, c"Brave".as_ptr());
            assert_eq!(gtk_widget_get_visible(input), 1);
            assert_eq!(gtk_widget_get_visible(wrapper), 1);
        }
        assert!(has_class(controls, c"standalone"));
        for (flag, class) in [
            (PRELIGHT, c"item-hover"),
            (FOCUSED, c"item-focus"),
            (ACTIVE, c"item-active"),
            (SELECTED, c"item-active"),
            (CHECKED, c"item-active"),
        ] {
            gtk_widget_set_state_flags(title, flag, 0);
            assert!(has_class(controls, class));
            gtk_widget_unset_state_flags(title, flag);
            assert!(!has_class(controls, class));
        }
        for end in [BUTTON_RELEASE, LEAVE, GRAB_BROKEN] {
            for kind in [BUTTON_PRESS, end] {
                let event = gdk_event_new(kind);
                assert_eq!(surface_event(input, event, controls), 0);
                assert_eq!(has_class(controls, c"item-pressed"), kind == BUTTON_PRESS);
                gdk_event_free(event);
            }
        }
        let clock_group = gtk_box_new(0, 0);
        gtk_widget_set_name(clock_group, c"controls".as_ptr());
        let clock_input = gtk_event_box_new();
        let clock = gtk_label_new(c"time".as_ptr());
        gtk_widget_set_name(clock, c"clock".as_ptr());
        gtk_container_add(clock_input, clock);
        gtk_container_add(clock_group, clock_input);
        gtk_container_add(row, clock_group);
        gtk_widget_show_all(clock_group);
        let lease = acquire(":calendar".into(), "clock".into());
        assert!(has_class(clock_group, c"popup-open"));
        assert!(!has_class(clock, c"calendar-open"));
        release(":calendar", lease);
        assert!(!has_class(clock_group, c"popup-open"));
        gtk_widget_destroy(window);
        assert!(tips().is_empty());
        assert!(STATE.with(|state| state.borrow().leases.is_empty()));
        running_apps::tests::workspace_groups();
        tray_geometry();
    }
    println!(
        "PASS: five tooltip modules and two connectivity surfaces, 250 cycles, updates, overlapping owners, fresh hover, disabled Calendar, owner death, widget cleanup"
    );
}

// Run on the same GTK thread as the other native checks.
unsafe fn tray_geometry() {
    unsafe extern "C" {
        fn gtk_image_new() -> Ptr;
        fn gtk_image_set_from_surface(image: Ptr, surface: Ptr);
        fn gtk_widget_get_preferred_width(widget: Ptr, min: *mut i32, natural: *mut i32);
        fn gtk_widget_get_preferred_height(widget: Ptr, min: *mut i32, natural: *mut i32);
        fn cairo_image_surface_create(format: i32, width: i32, height: i32) -> Ptr;
        fn cairo_image_surface_get_data(surface: Ptr) -> *mut u32;
        fn cairo_surface_mark_dirty(surface: Ptr);
        fn cairo_surface_destroy(surface: Ptr);
        fn g_object_get(object: Ptr, property: *const c_char, ...);
        fn cairo_image_surface_get_width(surface: Ptr) -> i32;
        fn cairo_image_surface_get_height(surface: Ptr) -> i32;
        fn gtk_widget_get_scale_factor(widget: Ptr) -> i32;
    }
    unsafe {
        let window = gtk_offscreen_window_new();
        let tray = gtk_box_new(0, 2);
        gtk_widget_set_name(tray, c"tray".as_ptr());
        gtk_container_add(window, tray);
        let add = || {
            let item = gtk_event_box_new();
            let image = gtk_image_new();
            gtk_container_add(item, image);
            gtk_container_add(tray, item);
            gtk_widget_show_all(window);
            (item, image)
        };
        let size = || {
            let (mut w, mut h) = (0, 0);
            gtk_widget_get_preferred_width(tray, std::ptr::null_mut(), &raw mut w);
            gtk_widget_get_preferred_height(tray, std::ptr::null_mut(), &raw mut h);
            (w, h)
        };
        let (_, image) = add();
        let scale = gtk_widget_get_scale_factor(image);
        let edge = 18 * scale;
        // Replace a wide icon with a tall one, each with asymmetric padding.
        for (w, h) in [(36, 12), (12, 36)] {
            let source = cairo_image_surface_create(0, 64, 64);
            let pixels = cairo_image_surface_get_data(source);
            for y in 7..7 + h {
                for x in 3..3 + w {
                    *pixels.add(y * 64 + x) = u32::MAX;
                }
            }
            cairo_surface_mark_dirty(source);
            gtk_image_set_from_surface(image, source);
            cairo_surface_destroy(source);
            let mut result: Ptr = null_mut();
            g_object_get(
                image,
                c"surface".as_ptr(),
                &raw mut result,
                std::ptr::null::<c_char>(),
            );
            assert!(!result.is_null());
            assert_eq!(cairo_image_surface_get_width(result), edge);
            assert_eq!(cairo_image_surface_get_height(result), edge);
            let data = cairo_image_surface_get_data(result);
            for y in 0..edge {
                for x in 0..edge {
                    let short_axis = if w > h { y } else { x };
                    let visible = (6 * scale..12 * scale).contains(&short_axis);
                    assert_eq!(*data.add((y * edge + x) as usize) != 0, visible);
                }
            }
            cairo_surface_destroy(result);
            assert_eq!(size(), (28, 28));
        }
        let (second, _) = add();
        assert_eq!(size(), (58, 28));
        gtk_widget_destroy(second);
        assert_eq!(size(), (28, 28));
        gtk_widget_destroy(window);
    }
}
