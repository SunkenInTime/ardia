use crate::host_window::{self, conformance::coordinator};

#[gpui::test]
fn linux_geometry_follows_gpui_bounds_and_visibility(cx: &mut gpui::TestAppContext) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    use ardia_ui::UiHost;

    let app = coordinator("hw-linux");
    let id = app.focused_window().expect("initial window");
    let handle = cx.update(|cx| {
        let handle =
            crate::shell::open_placeholder(cx, &app, Some(id.clone()), "Ardia", None).unwrap();
        app.register_gpui_window(id.clone(), handle);
        host_window::backend::observe(&app, &id, handle, cx);
        handle
    });
    assert!(host_window::is_visible(&app, &id));
    cx.simulate_window_resize(handle, gpui::size(gpui::px(910.), gpui::px(641.)));
    let frame = host_window::geometry(&app, &id).unwrap().frame;
    assert_eq!((frame.width, frame.height), (910., 641.));
    cx.simulate_window_visibility_change(handle, gpui::WindowVisibility::Hidden);
    assert!(!host_window::is_visible(&app, &id));
    cx.simulate_window_visibility_change(handle, gpui::WindowVisibility::Visible);
    assert!(host_window::is_visible(&app, &id));
    app.unregister_gpui_bridge(&id);
    assert!(host_window::geometry(&app, &id).is_none());
}

#[gpui::test]
fn linux_maximize_wakes_the_pump_and_a_plain_resize_does_not(cx: &mut gpui::TestAppContext) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    use ardia_ui::UiHost;
    use std::sync::atomic::Ordering;

    let app = coordinator("hw-linux-look");
    let id = app.focused_window().expect("initial window");
    let handle = cx.update(|cx| {
        let handle =
            crate::shell::open_placeholder(cx, &app, Some(id.clone()), "Ardia", None).unwrap();
        app.register_gpui_window(id.clone(), handle);
        host_window::backend::observe(&app, &id, handle, cx);
        handle
    });
    let wakes = crate::test_fixtures::count_wakes_on_this_thread(&app);
    let elsewhere = app.clone();
    std::thread::spawn(move || elsewhere.wake()).join().unwrap();
    cx.simulate_window_resize(handle, gpui::size(gpui::px(900.), gpui::px(600.)));
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    cx.update(|cx| {
        handle
            .update(cx, |_, window, _| window.zoom_window())
            .unwrap()
    });
    cx.simulate_window_resize(handle, gpui::size(gpui::px(1600.), gpui::px(1000.)));
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    assert!(host_window::geometry(&app, &id).unwrap().flags.is_zoomed());
}

#[gpui::test]
fn linux_a_resize_reaches_extensions_once_per_interval(cx: &mut gpui::TestAppContext) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    use ardia_engine::WindowCommand;
    use ardia_engine::mock::MockCall;
    use ardia_ui::UiHost;

    let (app, engine, id) =
        crate::extension_windows::tests::world_on(true, ardia_engine::EngineBackend::Linux);
    let handle = cx.update(|cx| {
        let handle =
            crate::shell::open_placeholder(cx, &app, Some(id.clone()), "Ardia", None).unwrap();
        app.register_gpui_window(id.clone(), handle);
        host_window::backend::observe(&app, &id, handle, cx);
        handle
    });
    crate::extension_windows::tests::settle(&app);
    let sizes = |since: usize| -> Vec<Option<(i32, i32)>> {
        engine.calls()[since..]
            .iter()
            .filter_map(|call| match call {
                MockCall::Window(_, WindowCommand::ExtensionWindow { size, .. }) => Some(*size),
                _ => None,
            })
            .collect()
    };
    let since = engine.calls().len();
    let drain = || while cx.executor().tick() {};
    let resize = |width: f32, height: f32, then_wait: u64| {
        cx.simulate_window_resize(handle, gpui::size(gpui::px(width), gpui::px(height)));
        drain();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(then_wait));
        drain();
        sizes(since)
    };
    assert_eq!(resize(1200., 700., 30), Vec::new());
    assert_eq!(resize(1300.4, 750., 69), Vec::new());
    let first = vec![Some((1504, 816))];
    assert_eq!(resize(1503.6, 816., 1), first);
    assert_eq!(resize(800., 600., 99), first);
    let both = vec![Some((1504, 816)), Some((801, 600))];
    assert_eq!(resize(801., 600., 1), both);
}

#[test]
fn only_another_window_of_ardia_in_front_covers_a_window_without_the_keyboard() {
    let ours = std::process::id();
    let keyboard = || Some(ardia_state::WindowId::new("w-1"));
    for (name, keyboard, in_front, covered) in [
        ("a web app is in front", None, Some(ours), true),
        ("another program is in front", None, Some(ours + 1), false),
        ("the desktop doesn't say", None, None, false),
        ("Ardia has the keyboard", keyboard(), Some(ours), false),
    ] {
        assert_eq!(
            host_window::backend::covered_by_our_own(keyboard, || in_front),
            covered,
            "{name}"
        );
    }
}
