use std::sync::Arc;

use crate::AppCoordinator;
use crate::coordinator::ShellEffect;
use crate::shell::{PlatformEffect, Shell, ShellMode};
use crate::sync_engine::actions::ActionContext;

#[gpui::test]
fn recovery_words_reach_the_clipboard_concealed_and_never_from_a_hidden_instance(
    cx: &mut gpui::TestAppContext,
) {
    let _scope = crate::control_scope::ControlScope::isolated();
    for (background, clipboard) in [(true, None), (false, Some("abandon art"))] {
        let store = Arc::new(crate::test_fixtures::fresh_store(
            state::ids::IdGen::with_launch("copy-words"),
        ));
        let app = AppCoordinator::new(
            store.clone(),
            Arc::new(engine::MockBrowserEngine::started()),
            crate::CoordinatorConfig {
                background,
                ..crate::CoordinatorConfig::default()
            },
        );
        let dir = tempfile::tempdir().unwrap();
        let engine = crate::sync_engine::SyncEngine::with_parts(
            dir.path(),
            true,
            store,
            Some(app.weak()),
            Box::new(crate::sync_engine::keys::FileKeyStore::new(dir.path())),
            Arc::new(crate::sync_engine::vault::PlainFolders),
            "Studio".into(),
            Default::default(),
        );
        let mut shell = Shell::new(app.clone(), ShellMode::Standalone);
        let context = ActionContext::new(engine, Arc::downgrade(&app));
        let copy = std::thread::spawn(move || {
            crate::platform::sync_actions::copy_concealed(&context, "abandon art")
        });
        while !copy.is_finished() {
            app.pump();
            for effect in app.take_effects() {
                if let ShellEffect::Platform(effect @ PlatformEffect::CopyConcealed(_)) = effect {
                    assert!(!format!("{effect:?}").contains("abandon"));
                    cx.update(|cx| effect.apply(&mut shell, cx));
                }
            }
            std::thread::yield_now();
        }
        assert_eq!(copy.join().unwrap(), clipboard.is_some());
        let copied = cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(copied.as_deref(), clipboard);
    }
}
