#[gpui::test]
fn scripts_hear_when_ardia_comes_to_the_front_and_leaves_it(cx: &mut gpui::TestAppContext) {
    let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
    use std::io::Write;
    use std::sync::Arc;

    use parking_lot::Mutex;

    struct Blank;
    impl gpui::Render for Blank {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            gpui::div()
        }
    }

    #[derive(Clone, Default)]
    struct Lines(Arc<Mutex<Vec<u8>>>);
    impl Write for Lines {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Lines {
        fn events(&self) -> Vec<String> {
            String::from_utf8(self.0.lock().clone())
                .unwrap()
                .lines()
                .map(|line| {
                    let line: serde_json::Value = serde_json::from_str(line).unwrap();
                    line["event"].as_str().unwrap().to_owned()
                })
                .collect()
        }
    }

    const CONNECTION: u64 = 0x5afe;
    let _scope = crate::control_scope::ControlScope::isolated();
    let app = crate::tab_lifecycle::tests::World::new(0).app;
    let lines = Lines::default();
    let writer: Box<dyn Write + Send> = Box::new(lines.clone());
    crate::control_events::connected(CONNECTION, Arc::new(Mutex::new(writer)));
    app.control_subscribe(
        CONNECTION,
        &serde_json::json!({"events": ["app.activated", "app.deactivated"]}),
    )
    .unwrap();
    let first: gpui::AnyWindowHandle = cx.add_window(|_, _| Blank).into();
    let second: gpui::AnyWindowHandle = cx.add_window(|_, _| Blank).into();
    let mut comes_forward = |window: Option<gpui::AnyWindowHandle>| {
        match window {
            Some(window) => window
                .update(cx, |_, window, _| window.activate_window())
                .unwrap(),
            None => {
                let front = cx.update(|cx| cx.active_window()).unwrap();
                gpui::VisualTestContext::from_window(front, cx).deactivate_window();
            }
        }
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.active_window()), window);
        cx.update(|cx| super::super::follow_platform_focus(&app, cx));
    };
    for window in [Some(first), Some(second), None, Some(second), Some(first)] {
        comes_forward(window);
    }
    comes_forward(None);
    let last = serde_json::json!({"event": "last"}).to_string();
    assert!(crate::control_events::send_line(CONNECTION, last));
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while lines.events().last().is_none_or(|event| event != "last") {
        assert!(std::time::Instant::now() < until, "{:?}", lines.events());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(
        lines.events(),
        [
            "app.deactivated",
            "app.activated",
            "app.deactivated",
            "last"
        ]
    );
    crate::control_events::closed(CONNECTION);
}
