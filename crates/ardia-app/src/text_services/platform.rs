use crate::coordinator::AppCoordinator;
use gpui::App;
use std::sync::Arc;

pub fn install(cx: &mut App, coordinator: Arc<AppCoordinator>) {
    crate::text_services::install_commands(cx);
    let linux = coordinator.backend() == ardia_engine::EngineBackend::Linux;
    let hidden = coordinator.hidden_instance();
    if hidden {
        let pages = linux.then(|| coordinator.clone());
        cx.isolate_clipboard(move |item| {
            if let Some(engine) = pages.as_ref().and_then(|pages| pages.engine()) {
                let text = ardia_ui::primitives::text_input::pasteboard_text(item);
                engine.write_private_clipboard_text(&text.unwrap_or_default());
            }
        });
    }
    if linux {
        cx.set_global(ardia_ui::primitives::text_input::EngineClipboard(
            std::rc::Rc::new(move || {
                let reply = coordinator
                    .engine()
                    .map(|engine| engine.read_clipboard_text(hidden));
                futures::FutureExt::boxed_local(async move { reply?.await.ok() })
            }),
        ));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    use ardia_engine::{EngineBackend, MockBrowserEngine};
    use ardia_ui::primitives::text_input::{EngineClipboard, read_clipboard_text};
    use gpui::{ClipboardItem, TestAppContext};

    use crate::coordinator::AppCoordinator;

    const PERSONS: &str = "the person's own copy";

    fn with_engine(background: bool, engine: MockBrowserEngine) -> Arc<AppCoordinator> {
        AppCoordinator::new(
            Arc::new(crate::test_fixtures::fresh_store(
                ardia_state::ids::IdGen::with_launch("hidden-clipboard"),
            )),
            Arc::new(engine),
            crate::CoordinatorConfig {
                background,
                scratch: true,
                ..crate::CoordinatorConfig::default()
            },
        )
    }

    fn system_text(cx: &TestAppContext) -> Option<String> {
        cx.read_from_clipboard().and_then(|item| item.text())
    }

    fn pasted(cx: &mut TestAppContext) -> Option<String> {
        let seen = Rc::new(RefCell::new(None));
        let record = seen.clone();
        cx.update(|cx| read_clipboard_text(cx, move |text, _| *record.borrow_mut() = text));
        cx.run_until_parked();
        seen.take()
    }

    #[gpui::test]
    fn a_hidden_instance_copies_and_pastes_without_the_system_clipboard(cx: &mut TestAppContext) {
        let _commands = crate::text_services::CommandsForTest::hold();
        for backend in [EngineBackend::Linux, EngineBackend::Windows] {
            let cx = &mut cx.new_app();
            cx.write_to_clipboard(ClipboardItem::new_string(PERSONS.into()));
            let coordinator = with_engine(
                true,
                MockBrowserEngine::started()
                    .reporting(backend)
                    .with_system_clipboard(PERSONS),
            );
            let engine = coordinator.engine().unwrap();
            cx.update(|cx| super::install(cx, coordinator));
            assert_eq!(
                cx.update(|cx| cx.has_global::<EngineClipboard>()),
                backend == EngineBackend::Linux
            );
            assert_eq!(pasted(cx), None);
            cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("a link".into())));
            assert_eq!(pasted(cx).as_deref(), Some("a link"));
            assert_eq!(engine.read_clipboard_text(false).block().unwrap(), PERSONS);
            assert_eq!(system_text(cx).as_deref(), Some(PERSONS));
        }
    }

    #[gpui::test]
    fn a_hidden_linux_instances_ui_and_pages_share_one_clipboard(cx: &mut TestAppContext) {
        let _commands = crate::text_services::CommandsForTest::hold();
        cx.write_to_clipboard(ClipboardItem::new_string(PERSONS.into()));
        let coordinator = with_engine(
            true,
            MockBrowserEngine::started()
                .reporting(EngineBackend::Linux)
                .with_private_clipboard(),
        );
        let pages = coordinator.engine().unwrap();
        cx.update(|cx| super::install(cx, coordinator));

        cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("a link".into())));
        assert_eq!(pages.read_clipboard_text(true).block().unwrap(), "a link");

        pages.write_private_clipboard_text("a page's words");
        assert_eq!(pasted(cx).as_deref(), Some("a page's words"));

        let picture = gpui::Image::from_bytes(gpui::ImageFormat::Png, vec![1]);
        cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_image(&picture)));
        assert_eq!(pages.read_clipboard_text(true).block().unwrap(), "");
        assert_eq!(pasted(cx), None);
        assert_eq!(system_text(cx).as_deref(), Some(PERSONS));
    }

    #[gpui::test]
    fn a_hidden_windows_instance_never_hands_its_copies_to_the_engine(cx: &mut TestAppContext) {
        let _commands = crate::text_services::CommandsForTest::hold();
        let coordinator = with_engine(
            true,
            MockBrowserEngine::started()
                .reporting(EngineBackend::Windows)
                .with_private_clipboard(),
        );
        let engine = coordinator.engine().unwrap();
        cx.update(|cx| super::install(cx, coordinator));
        cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("a link".into())));
        assert_eq!(engine.read_clipboard_text(true).block().unwrap(), "");
        assert_eq!(pasted(cx).as_deref(), Some("a link"));
    }

    #[gpui::test]
    fn a_visible_instance_copies_to_the_system_clipboard(cx: &mut TestAppContext) {
        let _commands = crate::text_services::CommandsForTest::hold();
        for backend in [EngineBackend::Linux, EngineBackend::Windows] {
            let cx = &mut cx.new_app();
            cx.write_to_clipboard(ClipboardItem::new_string(PERSONS.into()));
            let coordinator = with_engine(
                false,
                MockBrowserEngine::started()
                    .reporting(backend)
                    .with_private_clipboard(),
            );
            let engine = coordinator.engine().unwrap();
            cx.update(|cx| super::install(cx, coordinator));
            assert_eq!(
                cx.update(|cx| cx.has_global::<EngineClipboard>()),
                backend == EngineBackend::Linux
            );
            cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("a link".into())));
            assert_eq!(system_text(cx).as_deref(), Some("a link"));
            assert_eq!(engine.read_clipboard_text(true).block().unwrap(), "");
        }
    }

    #[gpui::test]
    fn a_visible_linux_instance_pastes_what_the_engine_reads(cx: &mut TestAppContext) {
        let _commands = crate::text_services::CommandsForTest::hold();
        cx.write_to_clipboard(ClipboardItem::new_string("gpui's own read".into()));
        let coordinator = with_engine(
            false,
            MockBrowserEngine::started()
                .reporting(EngineBackend::Linux)
                .with_system_clipboard(PERSONS),
        );
        cx.update(|cx| super::install(cx, coordinator));
        assert_eq!(pasted(cx).as_deref(), Some(PERSONS));
    }
}
