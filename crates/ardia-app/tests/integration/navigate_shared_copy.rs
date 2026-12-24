use ardia_app::control_scope::ControlScope;
use ardia_engine::TabCommand;
use ardia_engine::mock::MockCall;
use ardia_state::actions::{Action, NewTab};
use ardia_state::windows::WindowKind;
use ardia_state::{TabId, WindowId};
use ardia_ui::{HostCommand, UiHost};

use crate::common::Harness;

const PAGE: &str = "https://found.example/page";
const TYPED: &str = "https://typed.example/page";
const NEXT: &str = "https://next.example/page";

struct Shared {
    h: Harness,
    second: WindowId,
    page: TabId,
    copy: TabId,
}

fn page_loaded_elsewhere_while_a_blank_copy_is_on_screen() -> Shared {
    let h = Harness::new("navigate-copy");
    let first = h.window();
    let new = Action::NewTab {
        window: first,
        tab: NewTab {
            background: true,
            ..NewTab::default()
        },
    };
    let page = h.act(new).tab.expect("a tab");
    h.act(Action::GroupTabs {
        tabs: vec![page.clone()],
        name: "G".into(),
        pinned: true,
    });
    let open = Action::OpenWindow {
        kind: WindowKind::Main,
        profile: None,
        url: None,
        frame: None,
    };
    let second = h.act(open).window.expect("a window");
    let state = h.state();
    let mut copies = state.windows[&second].tab_ids.iter();
    let copy = copies
        .find(|t| state.tabs[*t].pin_key() == page.as_str())
        .expect("a copy")
        .clone();
    h.act(Action::ActivateTab { tab: copy.clone() });
    h.act(Action::Navigate {
        tab: page.clone(),
        input: PAGE.into(),
    });
    let state = h.state();
    assert_eq!(h.active(&second), copy, "the blank copy is on screen");
    assert_eq!(state.tabs[&copy].url, "");
    assert!(!state.tabs[&copy].page.has_page());
    assert!(state.tabs[&page].page.has_page());
    h.engine.take_calls();
    Shared {
        h,
        second,
        page,
        copy,
    }
}

impl Shared {
    fn assert_loaded_only(&self, url: &str) {
        let live = self.h.live(&self.page);
        let calls = self.h.engine.take_calls();
        let loads: Vec<_> = calls
            .iter()
            .filter_map(|call| match call {
                MockCall::Tab(tab, TabCommand::LoadUrl { url, .. }) => Some((*tab, url.as_str())),
                _ => None,
            })
            .collect();
        assert_eq!(loads, [(live, url)]);
    }
}

#[test]
fn an_address_typed_into_a_blank_copy_loads_in_the_page_that_moves_there() {
    let _scope = ControlScope::isolated();
    let shared = page_loaded_elsewhere_while_a_blank_copy_is_on_screen();
    let Shared {
        h,
        second,
        page,
        copy,
    } = &shared;
    h.app.send(HostCommand::Navigate(
        second.clone(),
        copy.clone(),
        TYPED.into(),
    ));
    h.pump();
    assert_eq!(h.active(second), *page, "the page moved to the window");
    shared.assert_loaded_only(TYPED);
}

#[test]
fn navigating_a_hidden_copy_loads_in_the_page_that_is_open() {
    let _scope = ControlScope::isolated();
    let shared = page_loaded_elsewhere_while_a_blank_copy_is_on_screen();
    let Shared { h, copy, .. } = &shared;
    h.act(Action::Navigate {
        tab: copy.clone(),
        input: TYPED.into(),
    });
    let state = h.state();
    let left = &state.tabs[copy];
    assert_ne!(h.active(&left.window_id), *copy, "the copy is hidden");
    assert!(!left.page.has_page(), "{:?}", left.page);
    h.engine.take_calls();
    h.act(Action::Navigate {
        tab: copy.clone(),
        input: NEXT.into(),
    });
    shared.assert_loaded_only(NEXT);
}
