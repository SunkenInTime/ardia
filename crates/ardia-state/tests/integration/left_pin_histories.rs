use crate::common::{World, reloaded};
use crate::forgotten_history_keys::{cleared_by, sent};
use ardia_state::BrowserState;
use ardia_state::actions::{Action, PageUpdate, Topics};
use ardia_state::closed::{
    ClosedLists, LeftHistory, MAX_CLEARED_HISTORIES, MAX_LEFT_HISTORIES, cleared_histories_of,
    without_left_histories,
};
use ardia_state::ids::{ProfileId, TabId, WindowId};
use ardia_state::model::TabPin;
use ardia_state::persistence::session::{LoadOptions, session_from_doc};
use ardia_state::windows::WindowKind;
use std::sync::Arc;

const HOME: &str = "https://home.example/";
const AWAY: &str = "https://away.example/page";

#[derive(Clone, Copy, Debug)]
enum Pin {
    FolderTab,
    Row,
    TopApp,
}

const PINS: [Pin; 3] = [Pin::FolderTab, Pin::Row, Pin::TopApp];

struct Work {
    w: World,
    profile: ProfileId,
    window: WindowId,
    pin: TabId,
}

fn go_to(w: &mut World, tab: &TabId, url: &str) {
    w.act(Action::UpdatePage {
        tab: tab.clone(),
        update: PageUpdate {
            url: Some(url.into()),
            loading: Some(false),
            ..PageUpdate::default()
        },
    });
}

fn open(w: &mut World, profile: &ProfileId) -> WindowId {
    let opened = w.act(Action::OpenWindow {
        kind: WindowKind::Main,
        profile: Some(profile.clone()),
        url: Some("https://start.example/".into()),
        frame: None,
    });
    opened.window.expect("a window")
}

impl Work {
    fn with(kind: Pin) -> Work {
        let mut w = World::new();
        w.open();
        let profile = w.create_profile("Work");
        let window = open(&mut w, &profile);
        let pin = w.open_tab(&window, HOME);
        go_to(&mut w, &pin, HOME);
        match kind {
            Pin::FolderTab => drop(w.act(Action::GroupTabs {
                tabs: vec![pin.clone()],
                name: "Folder".into(),
                pinned: true,
            })),
            Pin::Row => drop(w.set_pin(&pin, Some(TabPin::Row))),
            Pin::TopApp => drop(w.set_pin(&pin, Some(TabPin::TILE))),
        }
        w.open_tab(&window, "https://front.example/");
        Work {
            w,
            profile,
            window,
            pin,
        }
    }

    fn close_window(&mut self) {
        let window = self.window.clone();
        self.w.act(Action::CloseWindow { window });
    }

    fn open_again(&mut self) -> TabId {
        self.window = open(&mut self.w, &self.profile);
        let pin = self.pin.as_str();
        let mut tabs = self.w.state.tabs.values();
        let back = tabs.find(|tab| tab.pin_key() == pin && tab.window_id == self.window);
        back.expect("the pin is back").id.clone()
    }

    fn clear(&mut self) -> Vec<String> {
        let keys = cleared_by(&self.w.state, Some(&self.window));
        let window = Some(self.window.clone());
        self.w.act(Action::ClearRecentlyClosed { window });
        sent(&self.w.state, &keys)
    }

    fn waits_for(&self, tab: &TabId) -> Option<&str> {
        self.w.state.tabs[tab].page.pending_restore()
    }
}

#[test]
fn a_clear_names_the_page_a_pin_left_when_its_last_window_closed() {
    for kind in PINS {
        let mut work = Work::with(kind);
        let pin = work.pin.clone();
        go_to(&mut work.w, &pin, AWAY);
        work.close_window();
        let back = work.open_again();
        assert_eq!(work.w.state.tabs[&back].url, HOME, "{kind:?}");
        assert_eq!(work.waits_for(&back), None, "{kind:?}");
        let gone = vec![(work.profile.clone(), pin.to_string())];
        let waiting = |work: &Work| cleared_histories_of(&work.w.state, &work.profile);
        assert_eq!(waiting(&work), [], "{kind:?}: nobody cleared it yet");
        for _ in ["the engine fails", "the engine forgets"] {
            assert!(work.clear().contains(&pin.to_string()), "{kind:?}");
            assert!(waiting(&work).contains(&gone[0]), "{kind:?}");
        }
        let after = without_left_histories(&work.w.state, &gone).expect("a row went");
        assert!(!cleared_histories_of(&after, &work.profile).contains(&gone[0]));
        assert!(without_left_histories(&after, &gone).is_none(), "{kind:?}");
    }
}

#[test]
fn a_pin_closed_away_from_home_never_brings_the_old_page_back_with_its_window() {
    for kind in PINS {
        let mut work = Work::with(kind);
        let pin = work.pin.clone();
        go_to(&mut work.w, &pin, AWAY);
        work.w.close(&[&pin]);
        assert_eq!(work.w.state.tabs[&pin].url, HOME, "{kind:?}");
        work.close_window();
        let back = work.open_again();
        assert_eq!(work.w.state.tabs[&back].url, HOME, "{kind:?}");
        assert_eq!(work.waits_for(&back), None, "{kind:?}");
        assert!(work.clear().contains(&pin.to_string()), "{kind:?}");
    }
}

#[test]
fn a_pin_that_stays_where_it_is_keeps_its_history_through_the_window() {
    for kind in PINS {
        for last_page in [false, true] {
            let mut work = Work::with(kind);
            let pin = work.pin.clone();
            work.w
                .set_setting("pinnedTabsReopenAtPinnedUrl", !last_page);
            let url = if last_page { AWAY } else { HOME };
            go_to(&mut work.w, &pin, url);
            work.close_window();
            assert!(work.w.state.closed.left_histories.is_empty(), "{kind:?}");
            let back = work.open_again();
            assert_eq!(work.w.state.tabs[&back].url, url, "{kind:?}");
            assert_eq!(work.waits_for(&back), Some(pin.as_str()), "{kind:?}");
            assert!(!work.clear().contains(&pin.to_string()), "{kind:?}");
        }
    }
}

#[test]
fn a_pin_reopened_at_home_and_closed_there_has_its_own_history_again() {
    let mut work = Work::with(Pin::Row);
    let pin = work.pin.clone();
    go_to(&mut work.w, &pin, AWAY);
    work.w.close(&[&pin]);
    work.w.act(Action::ActivateTab { tab: pin.clone() });
    go_to(&mut work.w, &pin, HOME);
    let window = work.window.clone();
    work.w.open_tab(&window, "https://later.example/");
    let tabs = vec![pin.clone()];
    work.w.act(Action::SleepTabs { tabs });
    assert!(work.w.state.tabs[&pin].page.is_asleep());
    work.close_window();
    let back = work.open_again();
    assert_eq!(work.waits_for(&back), Some(pin.as_str()));
}

#[test]
fn a_page_loaded_into_a_sleeping_pin_is_a_history_of_its_own() {
    for relaunched in [false, true] {
        for loads in [false, true] {
            let mut work = Work::with(Pin::Row);
            let pin = work.pin.clone();
            go_to(&mut work.w, &pin, AWAY);
            work.w.close(&[&pin]);
            if loads {
                go_to(&mut work.w, &pin, HOME);
                let tabs = vec![pin.clone()];
                work.w.act(Action::SleepTabs { tabs });
            }
            if relaunched {
                work.w.state = reloaded(&work.w.state, work.w.now);
            }
            assert!(!work.w.state.tabs[&pin].page.has_page());
            work.close_window();
            let back = work.open_again();
            let expected = loads.then_some(pin.as_str());
            assert_eq!(work.waits_for(&back), expected, "{relaunched} {loads}");
        }
    }
}

#[test]
fn the_left_histories_survive_a_relaunch_and_leave_with_their_profile() {
    let mut work = Work::with(Pin::Row);
    let (pin, profile) = (work.pin.clone(), work.profile.clone());
    go_to(&mut work.w, &pin, AWAY);
    work.close_window();
    let row = LeftHistory {
        profile_id: profile.clone(),
        key: pin.to_string(),
        cleared: false,
    };
    assert_eq!(work.w.state.closed.left_histories.first(), Some(&row));
    let written: serde_json::Value = serde_json::from_str(&work.w.state.session_json()).unwrap();
    let expected = serde_json::json!([{ "profileId": profile, "key": pin }]);
    assert_eq!(written["leftHistories"], expected);
    work.w.state = reloaded(&work.w.state, work.w.now);
    assert_eq!(*work.w.state.closed.left_histories, [row]);
    work.w.act(Action::DeleteProfile { profile });
    assert!(work.w.state.closed.left_histories.is_empty());
}

#[test]
fn a_clear_in_another_profiles_window_leaves_them_alone() {
    let mut work = Work::with(Pin::Row);
    let pin = work.pin.clone();
    go_to(&mut work.w, &pin, AWAY);
    work.close_window();
    let home = work.w.state.window_order[0].clone();
    assert!(
        !cleared_by(&work.w.state, Some(&home))
            .iter()
            .any(|(_, key)| *key == pin.to_string())
    );
    work.w
        .act(Action::ClearRecentlyClosed { window: Some(home) });
    assert_eq!(work.w.state.closed.left_histories.len(), 1);
}

#[test]
fn a_session_keeps_no_more_left_histories_than_closed_tabs() {
    let mut work = Work::with(Pin::Row);
    let pin = work.pin.clone();
    let old = (0..MAX_LEFT_HISTORIES).map(|i| LeftHistory {
        profile_id: work.profile.clone(),
        key: format!("old-{i}"),
        cleared: false,
    });
    work.w.state.closed = Arc::new(ClosedLists {
        left_histories: old.collect::<Vec<_>>().into(),
        ..ClosedLists::default()
    });
    go_to(&mut work.w, &pin, AWAY);
    work.close_window();
    let left = &work.w.state.closed.left_histories;
    assert_eq!(left.len(), MAX_LEFT_HISTORIES);
    assert_eq!(left.last().map(|row| row.key.as_str()), Some(pin.as_str()));
    assert_eq!(left[0].key, "old-1");
}

#[test]
fn a_copy_that_never_had_the_page_leaves_nothing_behind() {
    for kind in PINS {
        for shown_in_both in [false, true] {
            let mut work = Work::with(kind);
            let pin = work.pin.clone();
            go_to(&mut work.w, &pin, HOME);
            let other = open(&mut work.w, &work.profile);
            let mut tabs = work.w.state.tabs.values();
            let copy = tabs.find(|t| t.window_id == other && t.pin_key() == pin.as_str());
            let copy = copy.expect("a copy").id.clone();
            if shown_in_both {
                work.w.act(Action::ActivateTab { tab: copy.clone() });
            }
            let holds = |tab: &TabId| work.w.state.tabs[tab].page.has_page();
            let without = if holds(&copy) { &work.window } else { &other };
            let window = without.clone();
            work.w.act(Action::CloseWindow { window });
            let left = &work.w.state.closed.left_histories;
            assert!(left.is_empty(), "{kind:?} {shown_in_both}: {left:?}");
        }
    }
}

#[test]
fn a_session_drops_the_left_histories_of_a_profile_it_no_longer_has() {
    let mut work = Work::with(Pin::Row);
    let row = |profile: ProfileId| LeftHistory {
        profile_id: profile,
        key: "tab-1".into(),
        cleared: false,
    };
    let kept = row(work.profile.clone());
    work.w.state.closed = Arc::new(ClosedLists {
        left_histories: vec![row(ProfileId::new("p-gone")), kept.clone()].into(),
        ..ClosedLists::default()
    });
    let serde_json::Value::Object(doc) = work.w.state.to_session_value() else {
        panic!("a session is an object");
    };
    let (data, _) = session_from_doc(doc, LoadOptions::default());
    let (back, discarded) = BrowserState::hydrate(data, work.w.now);
    assert_eq!(discarded, 1, "a dropped row keeps a copy of the file");
    assert_eq!(*back.closed.left_histories, [kept]);
}

#[test]
fn one_profiles_histories_never_push_out_anothers() {
    let mut work = Work::with(Pin::Row);
    let pin = work.pin.clone();
    let other = work.w.default_profile();
    let rows = |profile: &ProfileId, count: usize| {
        let profile = profile.clone();
        (0..count).map(move |i| LeftHistory {
            profile_id: profile.clone(),
            key: format!("{profile}-{i}"),
            cleared: false,
        })
    };
    let mine = MAX_LEFT_HISTORIES + 3;
    let old = rows(&other, MAX_LEFT_HISTORIES).chain(rows(&work.profile, mine));
    work.w.state.closed = Arc::new(ClosedLists {
        left_histories: old.collect::<Vec<_>>().into(),
        ..ClosedLists::default()
    });
    go_to(&mut work.w, &pin, AWAY);
    work.close_window();
    let left = &work.w.state.closed.left_histories;
    let of = |profile: &ProfileId| {
        let own = left.iter().filter(|row| row.profile_id == *profile);
        own.map(|row| row.key.clone()).collect::<Vec<_>>()
    };
    let all: Vec<String> = rows(&other, MAX_LEFT_HISTORIES)
        .map(|row| row.key)
        .collect();
    assert_eq!(of(&other), all);
    let own = of(&work.profile);
    assert_eq!(own.len(), MAX_LEFT_HISTORIES);
    assert_eq!(own[0], format!("{}-4", work.profile));
    assert_eq!(own.last().map(String::as_str), Some(pin.as_str()));
}

#[test]
fn a_page_that_loads_at_the_pinned_address_is_saved_as_the_pins_own() {
    let mut work = Work::with(Pin::Row);
    let pin = work.pin.clone();
    go_to(&mut work.w, &pin, AWAY);
    work.w.close(&[&pin]);
    work.w.act(Action::Navigate {
        tab: pin.clone(),
        input: HOME.into(),
    });
    let tab = &work.w.state.tabs[&pin];
    assert!(tab.page.has_page() && tab.url == HOME && tab.went_home_at.is_some());
    let loaded = work.w.act(Action::UpdatePage {
        tab: pin.clone(),
        update: PageUpdate {
            url: Some(HOME.into()),
            ..PageUpdate::default()
        },
    });
    assert_eq!(work.w.state.tabs[&pin].went_home_at, None);
    assert!(loaded.changes.topics.contains(Topics::TABS));
    assert!(!loaded.changes.cosmetic_only, "the session is saved");
}

#[test]
fn what_pins_leave_never_pushes_out_a_cleared_history() {
    let mut work = Work::with(Pin::Row);
    let pin = work.pin.clone();
    let rows = |count: usize, cleared: bool| {
        let profile_id = work.profile.clone();
        (0..count).map(move |i| LeftHistory {
            profile_id: profile_id.clone(),
            key: format!("{cleared}-{i}"),
            cleared,
        })
    };
    let waiting = MAX_CLEARED_HISTORIES + 1;
    let old = rows(waiting, true).chain(rows(MAX_LEFT_HISTORIES, false));
    work.w.state.closed = Arc::new(ClosedLists {
        left_histories: old.collect::<Vec<_>>().into(),
        ..ClosedLists::default()
    });
    go_to(&mut work.w, &pin, AWAY);
    work.close_window();
    let left = &work.w.state.closed.left_histories;
    let keys = |cleared: bool| {
        let of_kind = left.iter().filter(|row| row.cleared == cleared);
        of_kind.map(|row| row.key.as_str()).collect::<Vec<_>>()
    };
    assert_eq!(keys(true).len(), MAX_CLEARED_HISTORIES);
    assert_eq!(keys(true)[0], "true-1");
    assert_eq!(keys(false).len(), MAX_LEFT_HISTORIES);
    assert_eq!(keys(false)[0], "false-1");
    assert_eq!(keys(false).last(), Some(&pin.as_str()));
}
