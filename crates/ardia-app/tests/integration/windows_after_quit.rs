use ardia_engine::EngineEvent;
use ardia_state::actions::{Action, NewTab};
use ardia_state::persistence::session::{LoadOptions, session_from_doc};
use ardia_state::windows::WindowKind;
use ardia_state::{BrowserState, TabId, WindowId};
use serde_json::Value;

use crate::common::Harness;

const PAGE: &str = "https://found.example/page";

struct TwoWindows {
    h: Harness,
    windows: [WindowId; 2],
    page: TabId,
    blank: TabId,
}

fn page_in_one_window_and_a_blank_copy_in_the_other() -> TwoWindows {
    let h = Harness::new("quit-windows");
    let one = h.window();
    let new = Action::NewTab {
        window: one.clone(),
        tab: NewTab {
            background: true,
            ..NewTab::default()
        },
    };
    let page = h.act(new).tab.expect("a tab");
    let group = Action::CreateGroup {
        tabs: vec![page.clone()],
        name: "G".into(),
    };
    let group = h.act(group).group.expect("a group");
    h.act(Action::MoveGroup {
        group,
        before: None,
        pinned: true,
        parent: None,
    });
    let open = Action::OpenWindow {
        kind: WindowKind::Main,
        profile: None,
        url: None,
        frame: None,
    };
    let two = h.act(open).window.expect("a window");
    h.act(Action::Navigate {
        tab: page.clone(),
        input: PAGE.into(),
    });
    let state = h.state();
    let mut copies = state.windows[&two].tab_ids.iter();
    let blank = copies
        .find(|t| state.tabs[*t].pin_key() == page.as_str())
        .expect("a copy")
        .clone();
    assert_eq!(state.tabs[&blank].pinned_url.as_deref(), Some(PAGE));
    let two = TwoWindows {
        h,
        windows: [one, two],
        page,
        blank,
    };
    two.assert_untouched(&state, "before quitting");
    two
}

impl TwoWindows {
    fn assert_untouched(&self, state: &BrowserState, when: &str) {
        for window in &self.windows {
            assert!(state.windows.contains_key(window), "{when}: {window}");
        }
        assert_eq!(state.tabs[&self.page].url, PAGE, "{when}");
        assert_eq!(state.tabs[&self.blank].url, "", "{when}");
        let pages = state.tabs.values().filter(|t| t.url == PAGE);
        assert_eq!(pages.count(), 1, "{when}");
        assert!(state.closed.is_empty(), "{when}: nothing listed");
    }

    fn assert_kept_and_back_after_a_relaunch(&self) {
        let state = self.h.state();
        self.assert_untouched(&state, "while quitting");
        let Value::Object(saved) = state.to_session_value() else {
            panic!("the session is an object");
        };
        let (session, dropped) = session_from_doc(saved, LoadOptions::default());
        assert_eq!(dropped, 0);
        let again = BrowserState::from_session(session, 1_795_000_100_000);
        self.assert_untouched(&again, "after a relaunch");
    }
}

#[test]
fn windows_ardia_closes_while_quitting_come_back_as_they_were() {
    let two = page_in_one_window_and_a_blank_copy_in_the_other();
    two.h.app.hold_for_quit();
    for window in two.windows.clone() {
        two.h.act(Action::CloseWindow { window });
    }
    two.assert_kept_and_back_after_a_relaunch();
}

#[test]
fn windows_the_engine_closes_while_quitting_come_back_as_they_were() {
    let two = page_in_one_window_and_a_blank_copy_in_the_other();
    let engine_window = |window: &WindowId| two.h.app.engine_window(window);
    let closing = two.windows.each_ref().map(engine_window);
    two.h.app.hold_for_quit();
    for window in closing {
        let window = window.expect("the engine has the window");
        two.h.engine.emit(EngineEvent::WindowClosed { window });
        two.h.pump();
    }
    two.assert_kept_and_back_after_a_relaunch();
}
