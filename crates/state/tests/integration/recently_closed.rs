use crate::common::{World, check_invariants, reloaded};
use state::actions::{Action, PageUpdate};
use state::closed::MAX_CLOSED_TABS;
use state::ids::{IdGen, ProfileId, TabId, WindowId};
use state::model::{Orientation, PageKind, TabPin};
use state::tab_use::TabUse;
use state::windows::WindowKind;

fn open_in(w: &mut World, kind: WindowKind, profile: Option<ProfileId>) -> WindowId {
    w.act(Action::OpenWindow {
        kind,
        profile,
        url: Some("https://start.example/".into()),
        frame: None,
    })
    .window
    .expect("a window")
}

fn close_three(w: &mut World, window: &WindowId, prefix: &str) {
    for name in ["a", "b", "c"] {
        let tab = w.open_tab(window, &format!("{prefix}{name}.example"));
        w.close(&[&tab]);
    }
}

fn closed_for(w: &World, profile: &ProfileId) -> usize {
    w.state
        .closed
        .tabs
        .iter()
        .filter(|c| &c.tab.profile_id == profile)
        .count()
}

#[test]
fn clearing_empties_the_windows_profile_list_saves_it_and_leaves_other_profiles() {
    let mut w = World::new();
    let home = w.open();
    let work = w.create_profile("Work");
    let other = open_in(&mut w, WindowKind::Main, Some(work.clone()));
    close_three(&mut w, &home, "home-");
    close_three(&mut w, &other, "work-");
    let home_profile = w.default_profile();
    assert_eq!(closed_for(&w, &home_profile), 3);
    let outcome = w.act(Action::ClearRecentlyClosed {
        window: Some(home.clone()),
    });
    assert!(outcome.changes.persists_session());
    assert_eq!(closed_for(&w, &home_profile), 0);
    assert_eq!(closed_for(&w, &work), 3);
    assert!(
        w.try_act(Action::ReopenClosed {
            window: Some(home.clone())
        })
        .is_err(),
        "⇧⌘T reopens nothing in the cleared profile"
    );
    let again = reloaded(&w.state, w.now);
    assert_eq!(again.closed.tabs.len(), w.state.closed.tabs.len());
    let quiet = w.act(Action::ClearRecentlyClosed {
        window: Some(home.clone()),
    });
    assert!(
        !quiet.changes.persists_session(),
        "an empty list changes nothing"
    );
    check_invariants(&w.state);
}

#[test]
fn a_private_window_clears_nothing() {
    let mut w = World::new();
    let home = w.open();
    close_three(&mut w, &home, "p-home-");
    let secret = open_in(&mut w, WindowKind::Incognito, None);
    let tab = w.open_tab(&secret, "secret-closed.example");
    w.close(&[&tab]);
    let before = w.state.closed.tabs.len();
    w.act(Action::ClearRecentlyClosed {
        window: Some(secret.clone()),
    });
    assert_eq!(w.state.closed.tabs.len(), before);
}

#[test]
fn little_ardia_clears_its_own_profiles_list_only() {
    let mut w = World::new();
    let main = w.open();
    let work = w.create_profile("Work");
    let little = open_in(&mut w, WindowKind::LittleArdia, Some(work.clone()));
    close_three(&mut w, &main, "l-main-");
    let work_window = open_in(&mut w, WindowKind::Main, Some(work.clone()));
    close_three(&mut w, &work_window, "l-work-");
    w.act(Action::CloseWindow {
        window: work_window.clone(),
    });
    let main_before = closed_for(&w, &w.default_profile());
    w.act(Action::ClearRecentlyClosed {
        window: Some(little),
    });
    assert_eq!(closed_for(&w, &work), 0);
    assert!(
        w.state
            .closed
            .windows
            .iter()
            .all(|c| c.window.profile_id.as_ref() != Some(&work))
    );
    assert_eq!(closed_for(&w, &w.default_profile()), main_before);
}

#[test]
fn with_no_window_open_the_window_the_dock_brings_back_is_kept() {
    let mut w = World::new();
    let last = w.open();
    let tab = w.open_tab(&last, "kept-closed.example");
    w.close(&[&tab]);
    w.act(Action::CloseWindow {
        window: last.clone(),
    });
    let kept = w
        .state
        .closed
        .windows
        .last()
        .map(|c| (c.id.clone(), c.last_window));
    let before = (w.state.closed.tabs.len(), w.state.closed.windows.len());
    w.act(Action::ClearRecentlyClosed { window: None });
    assert_eq!(
        (w.state.closed.tabs.len(), w.state.closed.windows.len()),
        before,
        "with no window there is nothing to clear"
    );
    assert_eq!(
        w.state
            .closed
            .windows
            .last()
            .map(|c| (c.id.clone(), c.last_window)),
        kept
    );
}

#[test]
fn a_reopened_tab_uses_its_own_id_once_the_engine_takes_its_page() {
    let address = "https://history.example/";
    let chromium_binds = PageUpdate {
        engine_tab_id: Some(Some("7".into())),
        ..PageUpdate::default()
    };
    let webkit_commits = PageUpdate {
        history_taken: true,
        ..PageUpdate::default()
    };
    for update in [chromium_binds, webkit_commits] {
        let mut w = World::new();
        let home = w.open();
        let first = w.open_tab(&home, address);
        w.close(&[&first]);
        w.act(Action::ReopenClosed {
            window: Some(home.clone()),
        });
        let reopened = w.active(&home);
        assert_ne!(reopened, first);
        let pending = |w: &World| {
            w.state
                .tab(reopened.as_str())
                .and_then(|t| t.page.pending_restore().map(str::to_owned))
        };
        w.act(Action::UpdatePage {
            tab: reopened.clone(),
            update: PageUpdate {
                url: Some(address.into()),
                ..PageUpdate::default()
            },
        });
        assert_eq!(
            pending(&w).as_deref(),
            Some(first.as_str()),
            "an address alone takes no history"
        );
        let taken = w.act(Action::UpdatePage {
            tab: reopened.clone(),
            update,
        });
        assert_eq!(
            pending(&w),
            None,
            "the engine took the closed tab's history"
        );
        assert!(
            taken.changes.persists_session(),
            "the next launch reads the tab's own history"
        );
        w.close(&[&reopened]);
        let entry = w.state.closed.tabs.last().expect("closed again");
        assert_eq!(entry.tab_id.as_ref(), Some(&reopened));
        assert_eq!(
            entry.restore_from, None,
            "the next reopen takes what this tab's own close recorded"
        );
        check_invariants(&w.state);
    }
}

fn open_many(w: &mut World, window: &WindowId, count: usize, prefix: &str) -> Vec<TabId> {
    (0..count)
        .map(|n| w.open_tab(window, &format!("https://{prefix}{n}.example/")))
        .collect()
}

#[test]
fn undoing_a_clear_of_more_tabs_than_the_list_keeps_brings_every_tab_back() {
    let mut w = World::new();
    let window = open_in(&mut w, WindowKind::Main, None);
    open_many(&mut w, &window, MAX_CLOSED_TABS + 10, "tab-");
    let before = w.order(&window);
    w.act(Action::ClearUnpinned {
        window: window.clone(),
    });
    assert!(w.order(&window).len() < before.len());
    w.act(Action::UndoClear {
        window: window.clone(),
    });
    assert_eq!(w.order(&window), before);
    check_invariants(&w.state);
}

#[test]
fn every_tab_of_a_big_close_reopens_even_after_another_close_and_a_restart() {
    let mut w = World::new();
    let window = open_in(&mut w, WindowKind::Main, None);
    let kept = w.open_tab(&window, "https://kept.example/");
    let extra = w.open_tab(&window, "https://extra.example/");
    let many = open_many(&mut w, &window, MAX_CLOSED_TABS + 10, "tab-");
    let mut urls = w.urls(&window);
    w.close(&many.iter().collect::<Vec<_>>());
    w.close(&[&extra]);
    let mut w = World::from_state(reloaded(&w.state, w.now));
    w.ids = IdGen::with_launch("restarted");
    assert!(w.state.tab(kept.as_str()).is_some());
    for _ in 0..=many.len() {
        w.act(Action::ReopenClosed {
            window: Some(window.clone()),
        });
    }
    let mut back = w.urls(&window);
    urls.sort();
    back.sort();
    assert_eq!(back, urls);
    check_invariants(&w.state);
}

#[test]
fn the_list_holds_one_whole_big_close_and_drops_it_whole() {
    let mut w = World::new();
    let window = open_in(&mut w, WindowKind::Main, None);
    let big = MAX_CLOSED_TABS + 10;
    for prefix in ["first-", "second-"] {
        let tabs = open_many(&mut w, &window, big, prefix);
        w.close(&tabs.iter().collect::<Vec<_>>());
        assert_eq!(w.state.closed.tabs.len(), big);
        assert!(
            w.state
                .closed
                .tabs
                .iter()
                .all(|c| c.tab.url.contains(prefix))
        );
    }
    let singles = open_many(&mut w, &window, MAX_CLOSED_TABS, "single-");
    for tab in &singles {
        w.close(&[tab]);
    }
    assert_eq!(w.state.closed.tabs.len(), MAX_CLOSED_TABS);
}

const PIN_HOME: &str = "https://home.example/";
const PIN_PAGE: &str = "https://page.example/";

fn go_to(w: &mut World, tab: &TabId, url: &str) {
    w.act(Action::UpdatePage {
        tab: tab.clone(),
        update: PageUpdate {
            url: Some(url.into()),
            ..PageUpdate::default()
        },
    });
}

fn sleep(w: &mut World, tab: &TabId) {
    w.act(Action::SleepTabs {
        tabs: vec![tab.clone()],
    });
    assert_eq!(w.state.tabs[tab].page.kind, PageKind::Asleep);
}

fn pin_away_from_home(w: &mut World, window: &WindowId) -> TabId {
    let pin = w.open_tab(window, PIN_HOME);
    w.set_pin(&pin, Some(TabPin::Row));
    go_to(w, &pin, PIN_PAGE);
    w.open_tab(window, "https://front.example/");
    pin
}

fn copy_in(w: &World, window: &WindowId, pin: &TabId) -> TabId {
    w.order(window)
        .into_iter()
        .find(|id| w.state.tabs[id].pin_key() == pin.as_str())
        .expect("the window lists the pin")
}

fn pages_listed(w: &World) -> Vec<String> {
    w.state.closed.snapshots().map(|t| t.url.clone()).collect()
}

#[test]
fn closing_a_pin_lists_the_page_it_leaves_once_awake_or_asleep() {
    for asleep in [false, true] {
        for back_to_home in [true, false] {
            let case = format!("asleep: {asleep}, back to home: {back_to_home}");
            let mut w = World::new();
            w.set_setting("pinnedTabsReopenAtPinnedUrl", back_to_home);
            let window = w.open();
            let pin = pin_away_from_home(&mut w, &window);
            if asleep {
                sleep(&mut w, &pin);
            }
            w.close(&[&pin]);
            w.close(&[&pin]);
            let kept = if back_to_home { PIN_HOME } else { PIN_PAGE };
            assert_eq!(w.state.tabs[&pin].url, kept, "{case}");
            if asleep && !back_to_home {
                assert!(pages_listed(&w).is_empty(), "{case}: the pin still has it");
                continue;
            }
            assert_eq!(pages_listed(&w), [PIN_PAGE], "{case}");
            w.act(Action::ReopenClosed {
                window: Some(window.clone()),
            });
            let back = w.active(&window);
            assert_eq!(w.state.tabs[&back].url, PIN_PAGE, "{case}");
            assert!(w.state.tabs[&back].is_pinned(), "{case}");
            check_invariants(&w.state);
        }
    }
}

#[test]
fn closing_a_pin_two_windows_share_lists_its_page_once() {
    for asleep in [false, true] {
        let mut w = World::new();
        let first = w.open();
        let pin = pin_away_from_home(&mut w, &first);
        w.act(Action::ActivateTab { tab: pin.clone() });
        let second = w.open();
        let copy = copy_in(&w, &second, &pin);
        w.act(Action::ActivateTab { tab: copy });
        let holder = w.active(&second);
        let frozen = copy_in(&w, &first, &pin);
        assert_eq!(
            w.state.tabs[&frozen].page.kind,
            PageKind::Frozen {
                holder: holder.clone()
            }
        );
        assert_eq!(w.state.tabs[&frozen].url, PIN_PAGE);
        if asleep {
            w.open_tab(&second, "https://front.example/");
            w.open_tab(&first, "https://front.example/");
            sleep(&mut w, &holder);
        }
        w.close(&[&frozen]);
        assert_eq!(pages_listed(&w), [PIN_PAGE], "asleep: {asleep}");
        check_invariants(&w.state);
    }
}

fn relaunched_pin_in_two_windows(asleep: bool) -> (World, TabId, TabId) {
    let mut w = World::new();
    let first = w.open();
    let pin = w.open_tab(&first, PIN_HOME);
    w.set_pin(&pin, Some(TabPin::TILE));
    go_to(&mut w, &pin, PIN_PAGE);
    let second = w.open();
    let shown = copy_in(&w, &second, &pin);
    w.act(Action::ActivateTab { tab: shown });
    w.open_tab(&first, "https://front.example/");
    w.open_tab(&second, "https://front.example/");
    w.state = reloaded(&w.state, w.now);
    let copy = copy_in(&w, &second, &pin);
    let pin = copy_in(&w, &first, &pin);
    if !asleep {
        w.act(Action::ActivateTab { tab: pin.clone() });
        go_to(&mut w, &pin, PIN_PAGE);
    }
    (w, pin, copy)
}

#[test]
fn closing_a_sleeping_copy_lists_nothing_while_its_page_plays_elsewhere() {
    let (mut w, pin, copy) = relaunched_pin_in_two_windows(false);
    w.act(play(&pin));
    w.act(close(&[&copy]));
    assert!(w.state.tabs[&pin].page.has_page());
    assert!(pages_listed(&w).is_empty());
    check_invariants(&w.state);
}

#[test]
fn closing_a_pin_on_the_same_page_twice_keeps_the_older_entry_and_its_history() {
    for from_the_copy in [true, false] {
        let case = format!("second close from the sleeping copy: {from_the_copy}");
        let (mut w, pin, copy) = relaunched_pin_in_two_windows(false);
        w.act(close(&[&pin]));
        assert_eq!(pages_listed(&w), [PIN_PAGE], "{case}");
        let older = w.state.closed.tabs[0].clone();
        assert_eq!(older.tab_id.as_ref(), Some(&pin), "{case}");
        if from_the_copy {
            assert_eq!(w.state.tabs[&copy].url, PIN_PAGE, "{case}");
            assert!(!w.state.tabs[&copy].page.has_page(), "{case}");
            w.act(close(&[&copy]));
        } else {
            w.act(Action::ActivateTab { tab: pin.clone() });
            go_to(&mut w, &pin, PIN_PAGE);
            w.act(close(&[&pin]));
        }
        assert_eq!(pages_listed(&w), [PIN_PAGE, PIN_PAGE], "{case}");
        assert_eq!(w.state.closed.tabs[0], older, "{case}");
        w.act(Action::RestoreClosed {
            id: older.id.clone(),
            window: None,
        });
        let back = &w.state.tabs[&pin];
        assert_eq!(back.url, PIN_PAGE, "{case}");
        let history = older.restore_from.as_deref().unwrap_or(pin.as_str());
        assert_eq!(back.page.pending_restore(), Some(history), "{case}");
        check_invariants(&w.state);
    }
}

#[test]
fn restoring_a_pinned_visit_keeps_its_own_zoom_and_mute_together() {
    for kind in [TabPin::Row, TabPin::TILE] {
        for later_url in ["https://page.example/#later", "https://other.example/"] {
            for (first, later) in [(1.5, 0.75), (1.0, 1.5), (0.75, 1.0)] {
                for close_again in [false, true] {
                    let mut w = World::new();
                    let window = w.open();
                    let pin = w.open_tab(&window, PIN_HOME);
                    w.set_pin(&pin, Some(kind.clone()));
                    w.open_tab(&window, "https://front.example/");
                    for (url, zoom, muted, close) in [
                        (PIN_PAGE, first, true, true),
                        (later_url, later, false, close_again),
                    ] {
                        w.act(Action::ActivateTab { tab: pin.clone() });
                        go_to(&mut w, &pin, url);
                        w.act(Action::SetZoom {
                            tab: pin.clone(),
                            zoom,
                        });
                        w.act(Action::SetMuted {
                            tab: pin.clone(),
                            muted,
                        });
                        if close {
                            w.close(&[&pin]);
                        }
                    }
                    let older = &w.state.closed.tabs[0];
                    assert_eq!(older.tab.zoom, first);
                    w.act(Action::RestoreClosed {
                        id: older.id.clone(),
                        window: None,
                    });
                    let back = &w.state.tabs[&pin];
                    let expected = if close_again {
                        (PIN_PAGE, first, true)
                    } else {
                        (later_url, later, false)
                    };
                    assert_eq!((back.url.as_str(), back.zoom, back.muted), expected);
                    check_invariants(&w.state);
                }
            }
        }
    }
}

#[test]
fn closing_a_pinned_split_in_two_windows_at_once_lists_the_page_of_each() {
    for reversed in [false, true] {
        let mut w = World::new();
        let first = w.open();
        let pin = w.open_tab(&first, PIN_HOME);
        let beside = w.open_tab(&first, "https://beside.example/");
        w.act(Action::SplitTabs {
            tabs: vec![pin.clone(), beside],
            orientation: Orientation::Horizontal,
        });
        w.act(Action::PinTabs {
            tabs: vec![pin.clone()],
            pin: Some(TabPin::Row),
        });
        let second = w.open();
        let copy = copy_in(&w, &second, &pin);
        for pane in [&pin, &copy] {
            assert!(w.state.split_of(pane.as_str()).is_some());
            w.act(Action::ActivateTab { tab: pane.clone() });
            go_to(&mut w, pane, PIN_PAGE);
        }
        let mut panes = [&pin, &copy];
        assert!(panes.iter().all(|id| w.state.tabs[*id].page.has_page()));
        if reversed {
            panes.reverse();
        }
        w.act(close(&panes));
        for pane in panes {
            let entries = w.state.closed.tabs.iter().filter(|c| c.tab.url == PIN_PAGE);
            let entry = entries
                .filter(|c| c.tab_id.as_ref() == Some(pane))
                .map(|c| c.id.clone())
                .next()
                .unwrap_or_else(|| panic!("{pane} isn't listed, reversed: {reversed}"));
            w.act(Action::RestoreClosed {
                id: entry,
                window: None,
            });
            let back = &w.state.tabs[pane];
            assert_eq!(back.url, PIN_PAGE);
            assert_eq!(back.page.pending_restore(), Some(pane.as_str()));
        }
        check_invariants(&w.state);
    }
}

type Closes = fn(&TabId, &TabId) -> Vec<Action>;

#[test]
fn one_close_of_a_pin_and_its_sleeping_copy_lists_the_page_once() {
    let closes: [(&str, bool, Closes); 3] = [
        ("both asleep, together", true, |pin, copy| {
            vec![close(&[pin, copy])]
        }),
        ("unloaded from the sleeping copy", false, |_, copy| {
            vec![Action::UnloadTopApp { tab: copy.clone() }]
        }),
        (
            "playing in the other window, together",
            false,
            |pin, copy| vec![play(pin), close(&[pin, copy])],
        ),
    ];
    for (case, asleep, actions) in closes {
        let (mut w, pin, copy) = relaunched_pin_in_two_windows(asleep);
        for action in actions(&pin, &copy) {
            w.act(action);
        }
        assert_eq!(w.state.tabs[&pin].url, PIN_HOME, "{case}");
        assert_eq!(w.state.tabs[&copy].url, PIN_HOME, "{case}");
        assert_eq!(pages_listed(&w), [PIN_PAGE], "{case}");
        if !asleep {
            let listed = w.state.closed.tabs[0].tab_id.as_ref();
            assert_eq!(listed, Some(&pin), "{case}: it reopens where it was open");
        }
        check_invariants(&w.state);
    }
}

#[test]
fn closing_two_sleeping_copies_one_after_the_other_lists_the_page_for_each() {
    let (mut w, pin, copy) = relaunched_pin_in_two_windows(true);
    w.act(close(&[&copy]));
    w.act(close(&[&pin]));
    assert_eq!(pages_listed(&w), [PIN_PAGE, PIN_PAGE]);
    check_invariants(&w.state);
}

fn close(tabs: &[&TabId]) -> Action {
    Action::CloseTabs {
        tabs: tabs.iter().map(|id| (*id).clone()).collect(),
        last_closes_window: false,
    }
}

fn play(tab: &TabId) -> Action {
    Action::UpdatePage {
        tab: tab.clone(),
        update: PageUpdate {
            in_use: Some(TabUse::PLAYING),
            ..PageUpdate::default()
        },
    }
}
