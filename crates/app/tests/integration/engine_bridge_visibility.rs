use engine::mock::MockCall;
use engine::{EngineTabId, TabCommand};
use state::WindowId;
use state::actions::Action;
use state::windows::WindowKind;
use ui::UiHost;

use crate::common::Harness;

impl Harness {
    fn second_window(&self) -> WindowId {
        let before = self.windows(WindowKind::Main);
        self.app
            .dispatch_action(Action::OpenWindow {
                kind: WindowKind::Main,
                profile: None,
                url: Some("https://second.example/".into()),
                frame: None,
            })
            .unwrap();
        self.pump();
        self.windows(WindowKind::Main)
            .into_iter()
            .find(|window| !before.contains(window))
            .expect("a second window")
    }

    fn last_shown(&self, tab: EngineTabId) -> Option<bool> {
        self.engine
            .calls()
            .into_iter()
            .rev()
            .find_map(|call| match call {
                MockCall::Tab(id, TabCommand::NoteShown { shown }) if id == tab => Some(shown),
                _ => None,
            })
    }
}

#[test]
fn a_crashed_page_with_pointer_lock_no_longer_holds_the_sidebar_edge() {
    let h = Harness::new("holds");
    let window = h.windows(WindowKind::Main)[0].clone();
    let tab = h.open(&window, "https://game.example/");
    let live = h.live(&tab);
    h.engine
        .simulate_page_message(live, "exclusive", r#"{"pointerLock":true}"#, "", true)
        .unwrap();
    h.pump();
    assert!(h.app.page_holds_pointer(&tab));
    h.engine.simulate_renderer_crash(live).unwrap();
    h.pump();
    assert!(!h.app.page_holds_pointer(&tab));
}

#[test]
fn a_tab_moved_to_a_window_that_showed_it_first_stays_shown() {
    for destination_first in [false, true] {
        let h = Harness::new(if destination_first {
            "move-b"
        } else {
            "move-a"
        });
        let first = h.windows(WindowKind::Main)[0].clone();
        let second = h.second_window();
        let (from, to) = if destination_first {
            (second, first)
        } else {
            (first, second)
        };
        let tab = h.open(&from, "https://moved.example/");
        let live = h.live(&tab);
        assert_eq!(h.last_shown(live), Some(true));
        h.app
            .dispatch_action(Action::MoveTab {
                tab: tab.clone(),
                window: to.clone(),
                index: 0,
            })
            .unwrap();
        h.app
            .dispatch_action(Action::ActivateTab { tab: tab.clone() })
            .unwrap();
        h.pump();
        let state = h.app.store().snapshot();
        let listed = state.tab(tab.as_str()).expect("the moved tab");
        assert_eq!(listed.window_id, to);
        let active = state
            .window(to.as_str())
            .and_then(|w| w.active_tab().cloned());
        assert_eq!(active.as_ref(), Some(&tab));
        assert_eq!(
            h.last_shown(h.live(&tab)),
            Some(true),
            "destination reconciled first: {destination_first}"
        );
    }
}
