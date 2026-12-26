use ardia_state::TabId;
use ardia_state::actions::{Action, NewTab, PageUpdate};
use gpui::TestAppContext;

use super::support::Browser;
use crate::content::nav_buttons::back_msgs;
use crate::host::UiHost;
use crate::msg::Msg;
use crate::window::page_overlays::HistoryDirection;
use crate::window::swipe_done::finished_by_engine;
use crate::window::swipe_overlay::{PageSwipe, SwipePhase, effects_msgs};

fn swipe(tab: &TabId, phase: SwipePhase) -> PageSwipe {
    PageSwipe {
        tab: tab.clone(),
        phase,
        direction: HistoryDirection::Back,
        distance: 0.0,
        dy: 0.0,
        velocity: 0.0,
    }
}

fn linked_tab(browser: &Browser, cx: &mut TestAppContext, opener: &TabId) -> TabId {
    let tab = browser
        .host
        .store()
        .dispatch(Action::NewTab {
            window: browser.window.clone(),
            tab: NewTab {
                url: Some("https://child.example/".into()),
                opener: Some(opener.clone()),
                ..NewTab::default()
            },
        })
        .expect("a tab")
        .tab
        .expect("a tab id");
    cx.run_until_parked();
    browser.activate_tab(cx, &tab);
    tab
}

#[gpui::test]
fn a_swipe_the_engine_finished_does_what_the_back_button_does(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let parent = browser.active();
    let child = linked_tab(&browser, cx, &parent);
    let steps = |browser: &Browser| {
        let state = browser.state();
        let done = finished_by_engine(&swipe(&child, SwipePhase::Done)).expect("a finished swipe");
        let swiped = effects_msgs(&state, browser.host.as_ref(), &browser.window, done);
        let tab = state.tab(child.as_str()).expect("the child");
        assert_eq!(swiped, back_msgs(&state, tab, false));
        swiped
    };
    assert_eq!(
        steps(&browser),
        [
            Msg::Count("back_closes_to_opener"),
            Msg::CloseTab(child.clone()),
            Msg::Store(Action::ActivateTab {
                tab: parent.clone()
            }),
        ]
    );
    browser.update_page(
        cx,
        &child,
        PageUpdate {
            can_go_back: Some(true),
            ..PageUpdate::default()
        },
    );
    assert_eq!(steps(&browser), [Msg::Back(child.clone())]);
}

#[test]
fn only_a_swipe_the_engine_finished_skips_the_overlay() {
    let tab = TabId::new("t");
    for phase in [
        SwipePhase::Began,
        SwipePhase::Changed,
        SwipePhase::Ended,
        SwipePhase::Cancelled,
        SwipePhase::Swipe,
    ] {
        assert!(finished_by_engine(&swipe(&tab, phase)).is_none());
    }
}
