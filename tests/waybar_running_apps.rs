//! Exercise the native indicator on the existing GTK test thread.
use super::*;

fn client(id: i64, workspace: i64) -> Window {
    let address = format!("0x{id:x}");
    Window {
        order: window_order::WindowOrder::new(workspace, id, 0, "", &address),
        address,
        class: "Fixture".into(),
        pid: 0,
        title: format!("Title {id}"),
        recent: id,
    }
}

pub(crate) unsafe fn workspace_groups() {
    let window = gtk_offscreen_window_new();
    gtk_widget_set_size_request(window, 1280, 37);
    let wrapper = gtk_event_box_new();
    let controls = gtk_box_new(0, 0);
    surface_class(controls, GROUP, true);
    let input = gtk_event_box_new();
    let content = gtk_box_new(0, 0);
    let placeholder = gtk_label_new(c" ".as_ptr());
    gtk_container_add(window, wrapper);
    gtk_container_add(wrapper, controls);
    gtk_container_add(controls, input);
    gtk_container_add(input, content);
    gtk_container_add(content, placeholder);
    gtk_widget_show_all(window);
    STATE.with(|state| state.borrow_mut().watching = true); // No live compositor.
    attach(placeholder);

    let update = |active: &str, windows| {
        apply_update(Update {
            active: active.into(),
            windows,
            ..Update::default()
        });
    };
    // Sample the same clock offsets without sleeping or depending on the display Hz.
    let sample = |elapsed| {
        STATE.with(|state| {
            let bar = &mut state.borrow_mut().bars[0];
            bar.render_labels(elapsed);
            let widths = ["0x1", "0x2", "0x3"].map(|key| bar.items[key].frame.width);
            assert_eq!(widths.iter().sum::<i32>(), LABEL + LABEL_GAP);
            (bar.timeline, widths)
        })
    };
    let check = |addr: &str, workspace: i64| {
        STATE.with(|state| state.borrow_mut().bars[0].render_labels(SLIDE_US));
        STATE.with(|state| {
            let state = state.borrow();
            let bar = &state.bars[0];
            for (&id, &group) in &bar.groups {
                let style = gtk_widget_get_style_context(group);
                assert_eq!(
                    gtk_style_context_has_class(style, c"current".as_ptr()) != 0,
                    id == workspace
                );
            }
            for (key, item) in &bar.items {
                let id = state.apps[key].window.order.workspace;
                assert_eq!(gtk_widget_get_parent(item.button), bar.groups[&id]);
                assert_eq!(gtk_widget_get_visible(item.label) != 0, key == addr);
                assert_eq!(item.active, key == addr);
            }
            (bar.groups[&workspace], bar.items[addr].button)
        })
    };

    // Three windows with the same desktop identity, including a named workspace.
    update(
        "0x1",
        Some(vec![client(1, 42), client(2, 42), client(3, -8)]),
    );
    let (first, _) = check("0x1", 42);
    update("0x2", None);
    let (start, widths) = sample(70_000);
    let mut enabled: c_int = 0;
    g_object_get(
        gtk_widget_get_settings(window),
        c"gtk-enable-animations".as_ptr(),
        &mut enabled,
        std::ptr::null::<c_char>(),
    );
    assert_eq!(start.is_some(), enabled != 0);
    if enabled != 0 {
        assert!(widths[0] > 0 && widths[1] > 0);
        let opacity = STATE.with(|state| state.borrow().bars[0].items["0x2"].frame.opacity);
        assert!(opacity > 0.0 && opacity < 1.0);
        // A matching workspace event and client snapshot must not restart the slide.
        apply_update(Update {
            active: "0x2".into(),
            workspace: Some(42),
            ..Update::default()
        });
        update(
            "0x2",
            Some(vec![client(1, 42), client(2, 42), client(3, -8)]),
        );
        assert_eq!(sample(70_000), (start, widths));
        update("0x3", None);
        assert_eq!(sample(0).1, widths);
        assert!(sample(40_000).1.iter().all(|width| *width > 0));
        update("0x2", None);
    }
    let (group, button) = check("0x2", 42);
    assert_eq!(first, group);
    update("0x3", None);
    let (_, cross_group) = sample(70_000);
    assert_eq!(cross_group, [0, widths[0], widths[1]]);
    let (other, _) = check("0x3", -8);
    update("0x2", Some(vec![client(2, -8), client(3, -8)]));
    assert_eq!(check("0x2", -8), (other, button));
    STATE.with(|state| assert_eq!(state.borrow().bars[0].groups.len(), 1));

    update("0x10", Some((1..=16).map(|i| client(i, i)).collect()));
    check("0x10", 16);
    STATE.with(|state| {
        let state = state.borrow();
        let bar = &state.bars[0];
        assert_eq!(gtk_widget_get_visible(bar.overflow), 1);
        assert_eq!(gtk_widget_get_visible(bar.groups[&16]), 1);
        assert_eq!(gtk_widget_get_visible(bar.groups[&15]), 0);
    });
    update("", Some(vec![]));
    assert_eq!(gtk_widget_get_visible(wrapper), 0);
    gtk_widget_destroy(window);
    STATE.with(|state| assert!(state.borrow().bars.is_empty()));
}
