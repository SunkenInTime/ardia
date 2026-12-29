use crate::common::{T0, World, check_invariants, reloaded};
use ardia_state::actions::{Action, PageUpdate};
use ardia_state::closed::{
    ClosedGroup, ClosedLists, ClosedTab, ClosedWindow, Removed, forget_deleted_pages,
    forget_removed_pages,
};
use ardia_state::history::History;
use ardia_state::ids::{ProfileId, TabId, WindowId};
use ardia_state::model::{Millis, PageKind, TabPin};
use ardia_state::persistence::session::{LoadOptions, session_from_doc};
use ardia_state::state::BrowserState;
use ardia_state::windows::WindowKind;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::sync::Arc;

const HOUR: Millis = 3_600_000;

fn url(name: &str) -> String {
    format!("https://{name}.example/")
}

fn made<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

fn page(name: &str, profile: &str) -> Value {
    json!({ "url": url(name), "title": name.to_uppercase(), "profileId": profile })
}

fn tab(name: &str, profile: &str) -> ClosedTab {
    made(
        json!({ "id": format!("c-{name}"), "tabId": format!("t-{name}"), "windowId": "w",
        "index": 0, "closedAt": T0, "tab": page(name, profile) }),
    )
}

fn group(id: &str, names: &[&str]) -> ClosedGroup {
    made(json!({
        "id": id, "group": { "id": format!("g-{id}"), "name": "Group" }, "windowId": "w",
        "index": 0, "closedAt": T0,
        "tabs": names.iter().map(|n| page(n, "default")).collect::<Vec<_>>(),
        "tabIds": names.iter().map(|n| format!("t-{n}")).collect::<Vec<_>>(),
        "nested": [{ "id": "g-in", "parentId": format!("g-{id}"), "name": "In",
            "tabIndexes": [names.len() - 1] }],
    }))
}

fn window(id: &str, names: &[&str]) -> ClosedWindow {
    let last = names.len() - 1;
    made(json!({
        "id": id, "window": { "profileId": "default" }, "closedAt": T0,
        "tabs": names.iter().map(|n| page(n, "default")).collect::<Vec<_>>(),
        "groups": [{ "id": "g-w", "name": "Group", "tabIndexes": [0, last] }],
    }))
}

fn world(sync_tabs: bool) -> World {
    let mut w = World::new();
    w.open();
    let profiles = Arc::make_mut(&mut w.state.profiles);
    Arc::make_mut(profiles.get_mut("default").unwrap()).sync_tabs = sync_tabs;
    w.state.closed = Arc::new(ClosedLists {
        tabs: vec![tab("gone", "default"), tab("kept", "default")].into(),
        windows: vec![
            window("w-mixed", &["gone", "kept"]),
            window("w-gone", &["gone"]),
        ]
        .into(),
        groups: vec![group("mixed", &["gone", "kept"]), group("all", &["gone"])].into(),
        deleted_groups: vec![group("deleted", &["kept", "gone"])].into(),
        cleaned_tabs: vec![tab("gone", "default"), tab("kept", "default")].into(),
        private_cleaned: Default::default(),
        ..ClosedLists::default()
    });
    w
}

fn listed(w: &World) -> Vec<&str> {
    w.state
        .closed
        .snapshots()
        .map(|t| t.title.as_str())
        .collect()
}

fn single() -> [Action; 2] {
    let profile = ProfileId::new("default");
    [
        Action::RemoveHistory {
            profile: profile.clone(),
            url: url("gone"),
        },
        Action::RemoveHistoryPages {
            profile,
            urls: vec![url("gone")],
        },
    ]
}

fn clear(since: Option<Millis>, until: Millis) -> Action {
    Action::ClearHistory {
        profile: ProfileId::new("default"),
        since,
        until,
    }
}

#[test]
fn a_removed_page_leaves_every_closed_list_and_its_neighbours_stay_in_place() {
    for action in single() {
        let mut w = world(false);
        let outcome = w.act(action);
        assert!(outcome.changes.persists_session());
        assert_eq!(listed(&w), ["KEPT"; 5]);
        let closed = &w.state.closed;
        assert_eq!(closed.windows.len(), 1);
        assert_eq!(closed.windows[0].groups[0].tab_indexes, [0]);
        assert_eq!(
            closed.groups[0].tab_ids.as_deref(),
            Some(&["t-kept".to_owned()][..])
        );
        assert_eq!(closed.groups[0].nested[0].tab_indexes, [0]);
        assert!(closed.deleted_groups[0].nested.is_empty());
        let mut again = World::from_state(w.state.clone());
        let id = closed.deleted_groups[0].id.clone();
        again.act(Action::RestoreClosed { id, window: None });
        assert_eq!(again.state.groups.len(), 1);
        assert_eq!(reloaded(&w.state, w.now).closed.snapshots().count(), 5);
        assert!(!w.state.session_json().contains("gone.example"));
        check_invariants(&w.state);
    }
    let mut w = world(false);
    w.act(clear(None, T0 + HOUR));
    assert!(listed(&w).is_empty());
}

#[test]
fn with_all_open_tabs_on_only_recently_cleaned_keeps_what_sync_would_open_again() {
    for action in single().into_iter().chain([clear(None, T0 + HOUR)]) {
        let mut w = world(true);
        w.act(action);
        let closed = &w.state.closed;
        assert_eq!(closed.cleaned_tabs.len(), 2);
        assert!(!closed.tabs.iter().any(|c| c.tab.url == url("gone")));
        assert!(
            !closed
                .windows
                .iter()
                .any(|c| c.tabs.iter().any(|t| t.snapshot.url == url("gone")))
        );
    }
}

#[test]
fn a_range_goes_by_the_last_visit_and_else_by_when_the_tab_was_last_shown() {
    for while_the_engine_runs in [false, true] {
        let mut w = World::new();
        w.open();
        let visit = |w: &mut World, name: &str| {
            w.act(Action::RecordVisit {
                profile: ProfileId::new("default"),
                url: url(name),
                title: name.into(),
                favicon: None,
            });
        };
        visit(&mut w, "old");
        visit(&mut w, "both");
        w.now += 2 * HOUR;
        visit(&mut w, "both");
        visit(&mut w, "new");
        let now = w.now;
        let shown = |name: &str, at: Millis| {
            let mut entry = tab(name, "default");
            entry.tab.last_active_at = Some(at);
            entry.closed_at = now;
            entry
        };
        let mut closed_only = tab("closedonly", "default");
        closed_only.closed_at = now;
        w.state.closed = Arc::new(ClosedLists {
            tabs: vec![
                shown("old", now),
                shown("both", now - 2 * HOUR),
                shown("new", now),
                shown("unknownold", now - 2 * HOUR),
                shown("unknownnew", now),
                closed_only,
            ]
            .into(),
            ..ClosedLists::default()
        });
        if while_the_engine_runs {
            let removed = Removed::Visited {
                since: Some(now - HOUR),
                until: now,
                before: None,
            };
            let profile = ProfileId::new("default");
            assert!(forget_removed_pages(
                &mut w.state,
                &profile,
                removed,
                &|_| true
            ));
            assert!(w.state.history_of(&profile).unwrap().len() == 3);
        } else {
            w.act(clear(Some(now - HOUR), now));
        }
        assert_eq!(listed(&w), ["OLD", "UNKNOWNOLD"]);
    }
}

#[test]
fn pages_that_got_too_old_other_profiles_and_blank_tabs_lose_nothing() {
    let mut w = world(false);
    w.act(Action::RecordVisit {
        profile: ProfileId::new("default"),
        url: url("gone"),
        title: "gone".into(),
        favicon: None,
    });
    let before = w.state.closed.clone();
    w.act(Action::DropHistoryPages {
        profile: ProfileId::new("default"),
        urls: vec![url("gone")],
    });
    assert_eq!(w.state.closed, before);
    let history = w.state.history_of(&ProfileId::new("default")).unwrap();
    assert!(history.get(&url("gone")).is_none());

    let work = w.create_profile("Work");
    let mut blank = window("w-blank", &["gone"]);
    blank.tabs[0].snapshot.url.clear();
    blank.closed_at = 0;
    let closed = Arc::make_mut(&mut w.state.closed);
    closed.tabs = vec![
        tab("gone", work.as_str()),
        tab("gone", "incognito:1@default"),
    ]
    .into();
    closed.windows = vec![blank].into();
    let before = (closed.tabs.clone(), closed.windows.clone());
    for action in single() {
        w.act(action);
        let closed = &w.state.closed;
        assert_eq!((closed.tabs.clone(), closed.windows.clone()), before);
    }
    let until = w.now + HOUR;
    w.act(clear(None, until));
    assert_eq!(w.state.closed.tabs, before.0);
}

#[test]
fn undo_after_a_clear_never_brings_a_removed_page_back() {
    let mut w = World::new();
    let window = w.open();
    w.open_tab(&window, "gone.example");
    w.open_tab(&window, "kept.example");
    w.open_tab(&window, "selected.example");
    w.act(Action::ClearUnpinned {
        window: window.clone(),
    });
    assert!(!w.state.cleared.is_empty());
    let gone = w
        .state
        .closed
        .tabs
        .iter()
        .find(|c| c.tab.url.contains("gone"));
    let url = gone.unwrap().tab.url.clone();
    w.act(Action::RemoveHistory {
        profile: ProfileId::new("default"),
        url,
    });
    assert!(w.state.cleared.is_empty());
    assert!(w.try_act(Action::UndoClear { window }).is_err());
    assert_eq!(w.state.closed.tabs.len(), 1);
}

#[test]
fn a_removed_page_leaves_undo_even_when_the_closed_lists_no_longer_hold_it() {
    let mut w = World::new();
    let window = w.open();
    let gone = w.open_tab(&window, "gone.example");
    let gone = w.state.tabs[&gone].url.clone();
    w.open_tab(&window, "selected.example");
    w.act(Action::ClearUnpinned {
        window: window.clone(),
    });
    w.act(Action::ClearRecentlyClosed {
        window: Some(window),
    });
    assert!(w.state.closed.tabs.is_empty() && !w.state.cleared.is_empty());
    let profile = ProfileId::new("default");
    let pages = Removed::Pages(std::slice::from_ref(&gone));
    assert!(forget_removed_pages(&mut w.state, &profile, pages, &|_| {
        true
    }));
    assert!(w.state.cleared.is_empty());
}

#[test]
fn a_page_the_engine_removed_first_is_judged_by_its_visits_from_before() {
    let mut w = World::new();
    w.open();
    let mut before = History::default();
    before.record_visit(&url("loaded"), "", None, T0 - 60_000);
    before.record_visit(&url("yesterday"), "", None, T0 - 24 * HOUR);
    let entry = |name: &str, shown: Option<Millis>| {
        let mut entry = tab(name, "default");
        entry.tab.last_active_at = shown;
        entry
    };
    w.state.closed = Arc::new(ClosedLists {
        tabs: vec![
            entry("loaded", Some(T0 - 2 * HOUR)),
            entry("yesterday", None),
        ]
        .into(),
        ..ClosedLists::default()
    });
    let removed = Removed::Visited {
        since: Some(T0 - HOUR),
        until: T0,
        before: Some(&before),
    };
    let profile = ProfileId::new("default");
    assert!(forget_removed_pages(
        &mut w.state,
        &profile,
        removed,
        &|_| true
    ));
    assert_eq!(listed(&w), ["YESTERDAY"]);
}

#[test]
fn a_parked_pin_stays_and_only_forgets_the_page_it_was_on() {
    let doc = json!({
        "version": 2,
        "profiles": { "default": { "id": "default", "name": "Personal" } },
        "profileOrder": ["default"],
        "parkedPins": { "default": { "groups": [], "tabs": [
            { "id": "p1", "url": url("gone"), "title": "GONE", "customTitle": "Mine",
              "profileId": "default", "pin": "row", "pinnedUrl": url("home"),
              "favicon": "https://gone.example/icon.png", "restoreFrom": "t9" },
            { "id": "p2", "url": url("gone"), "title": "GONE", "profileId": "default",
              "pin": "row", "pinnedUrl": url("gone") },
        ] } },
    });
    let Value::Object(doc) = doc else {
        unreachable!()
    };
    let load = || {
        let (data, _) = session_from_doc(doc.clone(), LoadOptions::default());
        World::from_state(BrowserState::from_session(data, T0))
    };
    for action in single().into_iter().chain([clear(None, T0 + HOUR)]) {
        let mut w = load();
        let outcome = w.act(action);
        assert!(outcome.changes.persists_session());
        let pins = &w.state.persisted.parked_pins["default"].tabs;
        assert_eq!(pins.len(), 2);
        let away = &pins[0].snapshot;
        assert_eq!(
            (away.url.as_str(), away.title.as_str()),
            (url("home").as_str(), "")
        );
        assert_eq!(away.custom_title.as_deref(), Some("Mine"));
        assert!(away.favicon.is_none() && pins[0].restore_from.is_none());
        assert_eq!(pins[1].snapshot.url, url("gone"));
    }
}

#[test]
fn a_sleeping_pin_closed_by_hand_stays_pinned_and_its_listed_page_goes_with_the_history() {
    for action in single().into_iter().chain([clear(None, T0 + HOUR)]) {
        let mut w = World::new();
        w.set_setting("pinnedTabsReopenAtPinnedUrl", true);
        let window = w.open();
        let pin = w.open_tab(&window, &url("home"));
        w.set_pin(&pin, Some(TabPin::Row));
        let update = PageUpdate {
            url: Some(url("gone")),
            ..PageUpdate::default()
        };
        w.act(Action::UpdatePage {
            tab: pin.clone(),
            update,
        });
        w.open_tab(&window, &url("front"));
        w.act(Action::SleepTabs {
            tabs: vec![pin.clone()],
        });
        assert_eq!(w.state.tabs[&pin].page.kind, PageKind::Asleep);
        w.close(&[&pin]);
        let pages: Vec<_> = w.state.closed.snapshots().map(|t| t.url.clone()).collect();
        assert_eq!(pages, [url("gone")]);
        let outcome = w.act(action);
        assert!(outcome.changes.persists_session());
        for state in [&w.state, &reloaded(&w.state, w.now)] {
            assert_eq!(state.closed.snapshots().count(), 0);
            assert!(state.tabs[&pin].is_pinned());
            assert_eq!(state.tabs[&pin].url, url("home"));
        }
        assert!(!w.state.session_json().contains("gone.example"));
        check_invariants(&w.state);
    }
}

#[test]
fn clearing_after_the_last_window_closed_keeps_its_pins() {
    let mut w = World::new();
    let window = w.open();
    let pin = w.open_tab(&window, "pinned.example");
    w.set_pin(&pin, Some(TabPin::Row));
    w.open_tab(&window, "gone.example");
    w.act(Action::CloseWindow { window });
    assert!(w.state.closed.snapshots().any(|t| t.url.contains("gone")));
    let until = w.now;
    w.act(clear(None, until));
    assert!(!w.state.closed.snapshots().any(|t| t.url.contains("gone")));
    w.act(Action::OpenLastWindowOrNew);
    let pins: Vec<_> = w.state.tabs.values().filter(|t| t.is_pinned()).collect();
    assert_eq!(pins.len(), 1);
    assert!(pins[0].url.contains("pinned"));
    assert!(!w.state.tabs.values().any(|t| t.url.contains("gone")));
    check_invariants(&w.state);
}

#[test]
fn clear_recently_closed_leaves_recently_cleaned_alone() {
    let mut w = World::new();
    let window = w.open();
    let cleaned: TabId = w.open_tab(&window, "cleaned.example");
    let closed = w.open_tab(&window, "closed.example");
    w.open_tab(&window, "open.example");
    w.act(Action::CleanUpTabs {
        tabs: vec![cleaned],
    });
    w.close(&[&closed]);
    let window: Option<WindowId> = Some(window);
    w.act(Action::ClearRecentlyClosed { window });
    assert!(w.state.closed.tabs.is_empty());
    assert_eq!(w.state.closed.cleaned_tabs.len(), 1);
}

#[test]
fn a_private_windows_closed_tabs_and_the_regular_ones_never_touch_each_other() {
    let mut w = World::new();
    let regular = w.open();
    let private = w
        .act(Action::OpenWindow {
            kind: WindowKind::Incognito,
            profile: None,
            url: Some(url("start")),
            frame: None,
        })
        .window
        .unwrap();
    for window in [&regular, &private] {
        let tab = w.open_tab(window, "same.example");
        w.open_tab(window, "open.example");
        w.close(&[&tab]);
    }
    let private_profile = w.state.windows[&private].profile_id.clone();
    let closed = |w: &World| -> Vec<bool> {
        let tabs = w.state.closed.tabs.iter();
        tabs.map(|c| c.tab.profile_id.is_incognito()).collect()
    };
    assert_eq!(closed(&w), [false, true]);
    let put_away = w.open_tab(&private, "putaway.example");
    w.open_tab(&private, "selected.example");
    w.act(Action::CleanUpTabs {
        tabs: vec![put_away],
    });
    let cleaned = |w: &World| w.state.cleaned_tabs_for(private.as_str()).len();
    assert_eq!(cleaned(&w), 1);
    let mut other = World::from_state(w.state.clone());
    other.now = w.now;
    other.act(Action::ClearHistory {
        profile: private_profile,
        since: None,
        until: w.now,
    });
    assert!(closed(&other).contains(&false));
    assert_eq!(cleaned(&other), 0);
    let until = w.now;
    w.act(clear(None, until));
    assert_eq!((closed(&w), cleaned(&w)), (vec![true], 1));
}

fn pinned(state: &BrowserState) -> Vec<(String, String, String)> {
    let mut rows: Vec<_> = state
        .tabs
        .values()
        .filter_map(|t| {
            let folder = state
                .groups
                .values()
                .find(|g| g.pinned && g.tab_ids.contains(&t.id));
            let place = match (&t.pin, folder) {
                (Some(pin), _) => format!("{pin:?}"),
                (None, Some(folder)) => format!("folder {}", folder.name),
                (None, None) => return None,
            };
            Some((place, t.url.clone(), t.title.clone()))
        })
        .collect();
    rows.sort();
    rows
}

#[test]
fn all_time_loses_nothing_pinned_with_the_window_open_or_closed_and_after_a_restart() {
    for windows_closed in [false, true] {
        let mut w = World::new();
        let window = w.open();
        let named = |w: &mut World, name: &str| {
            let tab = w.open_tab(&window, &format!("{name}.example"));
            let update = PageUpdate {
                title: Some(name.to_uppercase()),
                ..PageUpdate::default()
            };
            w.act(Action::UpdatePage {
                tab: tab.clone(),
                update,
            });
            tab
        };
        let row = named(&mut w, "row");
        let top_app = named(&mut w, "topapp");
        let folder = vec![named(&mut w, "foldera"), named(&mut w, "folderb")];
        let gone = named(&mut w, "gone");
        named(&mut w, "open");
        w.set_pin(&row, Some(TabPin::Row));
        w.set_pin(&top_app, Some(TabPin::TILE));
        w.act(Action::GroupTabs {
            tabs: folder,
            name: "Folder".into(),
            pinned: true,
        });
        w.close(&[&gone]);
        let before = pinned(&w.state);
        assert_eq!(before.len(), 4);
        if windows_closed {
            w.act(Action::CloseWindow {
                window: window.clone(),
            });
        }
        let until = w.now;
        w.act(clear(None, until));
        assert!(!w.state.closed.snapshots().any(|t| t.url.contains("gone")));
        for state in [w.state.clone(), reloaded(&w.state, w.now)] {
            let mut again = World::from_state(state);
            again.now = w.now;
            if again.state.windows.is_empty() {
                again.act(Action::OpenLastWindowOrNew);
            }
            assert_eq!(pinned(&again.state), before);
            check_invariants(&again.state);
        }
    }
}

#[test]
fn removing_a_page_no_closed_entry_holds_copies_none_of_the_lists() {
    let mut w = world(false);
    let before = Arc::clone(&w.state.closed);
    w.act(Action::RemoveHistory {
        profile: ProfileId::new("default"),
        url: url("elsewhere"),
    });
    assert!(Arc::ptr_eq(&before, &w.state.closed));
}

#[test]
fn every_way_to_delete_a_page_forgets_the_typed_redirects_from_and_to_it() {
    let profile = ProfileId::default_profile();
    let (page, landing, other) = (url("page"), url("landing"), url("other"));
    let redirects = [
        (url("typed"), page.clone()),
        (page.clone(), landing),
        (other.clone(), url("elsewhere")),
    ];
    let urls = vec![page.clone()];
    let deletions = [
        Action::RemoveHistory {
            profile: profile.clone(),
            url: page,
        },
        Action::RemoveHistoryPages {
            profile: profile.clone(),
            urls: urls.clone(),
        },
        Action::DropHistoryPages {
            profile: profile.clone(),
            urls: urls.clone(),
        },
        Action::ClearHistory {
            profile: profile.clone(),
            since: Some(T0 + HOUR),
            until: T0 + 2 * HOUR,
        },
    ];
    let recorded = || {
        let ids = ardia_state::ids::IdGen::with_launch("redirects");
        let store = ardia_state::BrowserStore::in_memory(BrowserState::default(), ids);
        for (url, target_url) in &redirects {
            let action = Action::RecordTypedRedirect {
                profile: profile.clone(),
                url: url.clone(),
                target_url: target_url.clone(),
                title: String::new(),
                favicon: None,
                counts_visit: true,
            };
            let at = if *url == other { T0 } else { T0 + HOUR };
            store.dispatch_at(action, at).unwrap();
        }
        assert_eq!(store.snapshot().suggestion_redirects(&profile).len(), 3);
        store
    };
    let left = |state: &BrowserState| -> Vec<String> {
        let rows = state.suggestion_redirects(&profile);
        rows.iter().map(|row| row.url.clone()).collect()
    };
    for deletion in deletions {
        let store = recorded();
        let what = format!("{deletion:?}");
        store.dispatch_at(deletion, T0 + 3 * HOUR).unwrap();
        assert_eq!(left(&store.snapshot()), [other.as_str()], "{what}");
    }
    let mut state = (*recorded().snapshot()).clone();
    assert!(forget_deleted_pages(&mut state, &profile, &urls, &|_| true));
    assert_eq!(left(&state), [other.as_str()], "a deletion through sync");
    assert!(!forget_deleted_pages(&mut state, &profile, &urls, &|_| {
        true
    }));
    assert!(!forget_deleted_pages(&mut state, &profile, &[], &|_| true));
}
