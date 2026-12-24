use crate::common::{World, lost_for_good, lost_pages};
use ardia_state::actions::{Action, PageUpdate};
use ardia_state::ids::{TabId, WindowId};
use ardia_state::model::TabPin;
use ardia_state::state::BrowserState;
use std::sync::Arc;

const HOME: &str = "https://home.example/";
const PAGE: &str = "https://page.example/";
const OTHER: &str = "https://other.example/";
const FRONT: &str = "https://front.example/";

struct Step {
    w: World,
    before: BrowserState,
    action: Action,
}

impl Step {
    fn take(mut w: World, action: Action) -> Step {
        let before = w.state.clone();
        w.act(action.clone());
        Step { w, before, action }
    }

    fn unexplained(&self) -> Vec<TabId> {
        lost_for_good(&self.before, &self.action, &self.w.state, self.w.now)
    }

    fn explained(&self) -> Vec<(String, Option<&'static str>)> {
        lost_pages(&self.before, &self.action, &self.w.state, self.w.now)
            .into_iter()
            .map(|(id, issue)| (self.before.tabs[&id].url.clone(), issue))
            .collect()
    }

    fn holds(&self, url: &str) -> bool {
        let state = &self.w.state;
        state.tabs.values().any(|t| t.url == url) || state.closed.snapshots().any(|t| t.url == url)
    }
}

fn go_to(w: &mut World, tab: &TabId, url: &str) {
    w.act(Action::ActivateTab { tab: tab.clone() });
    w.act(Action::UpdatePage {
        tab: tab.clone(),
        update: PageUpdate {
            url: Some(url.into()),
            ..PageUpdate::default()
        },
    });
}

fn closed_tab() -> (Step, TabId) {
    let mut w = World::new();
    let window = w.open();
    let tab = w.open_tab(&window, PAGE);
    w.open_tab(&window, FRONT);
    let close = Action::CloseTabs {
        tabs: vec![tab.clone()],
        last_closes_window: false,
    };
    (Step::take(w, close), tab)
}

fn deleted_group() -> (Step, TabId) {
    let mut w = World::new();
    let window = w.open();
    let tab = w.open_tab(&window, PAGE);
    w.open_tab(&window, FRONT);
    w.act(Action::GroupTabs {
        tabs: vec![tab.clone()],
        name: "Docs".into(),
        pinned: true,
    });
    let group = w.state.group_of(tab.as_str()).unwrap().id.clone();
    (Step::take(w, Action::DeleteGroup { group }), tab)
}

fn pin_on_two_pages() -> (World, WindowId, WindowId, TabId, TabId) {
    pin_on(PAGE)
}

fn pin_on(first: &str) -> (World, WindowId, WindowId, TabId, TabId) {
    let mut w = World::new();
    let one = w.open();
    let pin = w.open_tab(&one, HOME);
    w.set_pin(&pin, Some(TabPin::Row));
    let two = w.open();
    go_to(&mut w, &pin, first);
    w.open_tab(&one, FRONT);
    w.act(Action::SleepTabs {
        tabs: vec![pin.clone()],
    });
    let copy = w.order(&two)[0].clone();
    go_to(&mut w, &copy, OTHER);
    (w, one, two, pin, copy)
}

fn only_tab_moved_onto_its_sleeping_copy() -> Step {
    let (mut w, one, two, _, copy) = pin_on_two_pages();
    for other in w.order(&two) {
        if other != copy {
            w.close(&[&other]);
        }
    }
    assert_eq!(w.order(&two), std::slice::from_ref(&copy));
    let step = Action::MoveTab {
        tab: copy,
        window: one,
        index: 0,
    };
    Step::take(w, step)
}

#[test]
fn a_closed_tab_listed_with_its_own_page_is_not_lost() {
    for (step, _) in [closed_tab(), deleted_group()] {
        assert!(step.holds(PAGE));
        assert!(step.explained().is_empty());
    }
}

#[test]
fn a_closed_tab_listed_with_another_page_is_lost() {
    let (mut step, tab) = closed_tab();
    let closed = Arc::make_mut(&mut step.w.state.closed);
    closed.tabs.last_mut().unwrap().tab.url = OTHER.into();
    assert!(!step.holds(PAGE));
    assert_eq!(step.unexplained(), [tab]);
}

#[test]
fn a_deleted_group_listed_with_another_page_is_lost() {
    let (mut step, tab) = deleted_group();
    let closed = Arc::make_mut(&mut step.w.state.closed);
    closed.deleted_groups.last_mut().unwrap().tabs[0].url = OTHER.into();
    assert!(!step.holds(PAGE));
    assert_eq!(step.unexplained(), [tab]);
}

#[test]
fn a_closed_tab_that_is_listed_nowhere_is_lost() {
    let (mut step, tab) = closed_tab();
    Arc::make_mut(&mut step.w.state.closed).tabs.clear();
    assert_eq!(step.unexplained(), [tab]);
}

#[test]
fn a_page_open_in_another_tab_is_not_lost_with_its_window() {
    let (mut w, one, two, ..) = pin_on_two_pages();
    w.open_tab(&two, PAGE);
    let step = Step::take(w, Action::CloseWindow { window: one });
    assert!(step.holds(PAGE));
    assert_eq!(step.explained(), []);
}

#[test]
fn a_pins_home_is_not_lost_with_its_window_while_another_copy_leads_there() {
    let (w, one, _, pin, copy) = pin_on(HOME);
    let (left, stays) = (&w.state.tabs[&pin], &w.state.tabs[&copy]);
    assert_eq!(
        (left.window_id.clone(), left.url.as_str()),
        (one.clone(), HOME)
    );
    assert!(left.last_active_at > left.created_at);
    assert_eq!(stays.url, OTHER);
    assert_eq!(stays.pinned_url.as_deref(), Some(HOME));
    let step = Step::take(w, Action::CloseWindow { window: one });
    assert!(!step.holds(HOME));
    assert_eq!(step.explained(), []);
}

#[test]
fn an_exception_names_a_fault_that_still_happens() {
    let known = |issue| vec![(PAGE.to_owned(), Some(issue))];
    let fixed = "this fault is fixed: remove its exception from known_fault";

    let (w, one, ..) = pin_on_two_pages();
    let step = Step::take(w, Action::CloseWindow { window: one });
    assert!(!step.holds(PAGE));
    assert_eq!(step.explained(), known("#14436"), "{fixed}");
    assert!(step.unexplained().is_empty());

    let step = only_tab_moved_onto_its_sleeping_copy();
    assert!(!step.holds(PAGE));
    assert_eq!(step.explained(), known("#15358"), "{fixed}");
    assert!(step.unexplained().is_empty());
}
