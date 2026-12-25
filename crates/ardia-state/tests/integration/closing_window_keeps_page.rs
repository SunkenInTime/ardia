use crate::common::{World, check_invariants, reloaded};
use ardia_state::actions::{Action, NewTab, PageUpdate};
use ardia_state::ids::{GroupId, TabId, WindowId};
use ardia_state::model::{Orientation, PageKind, TabPin};
use ardia_state::windows::WindowKind;
use std::sync::Arc;

const PAGE: &str = "https://found.example/page";
const OTHER: &str = "https://other.example/page";
const FRONT: &str = "https://front.example/";

struct Shown {
    w: World,
    window: WindowId,
    page: TabId,
    copies: Vec<TabId>,
    group: GroupId,
}

fn load(w: &mut World, tab: &TabId, url: &str) {
    w.act(Action::UpdatePage {
        tab: tab.clone(),
        update: PageUpdate {
            url: Some(url.into()),
            title: Some("Found".into()),
            loading: Some(false),
            ..PageUpdate::default()
        },
    });
}

fn blank_tab(window: &WindowId) -> Action {
    Action::NewTab {
        window: window.clone(),
        tab: NewTab {
            background: true,
            ..NewTab::default()
        },
    }
}

fn pin_group(w: &mut World, tabs: Vec<TabId>) -> GroupId {
    let name = "G".to_owned();
    let group = w.act(Action::CreateGroup { tabs, name }).group.unwrap();
    w.act(Action::MoveGroup {
        group: group.clone(),
        before: None,
        pinned: true,
        parent: None,
    });
    group
}

fn copy_in(w: &World, window: &WindowId, pin: &TabId) -> TabId {
    let tabs = &w.state.windows[window].tab_ids;
    let copy = |t: &&TabId| w.state.tabs[*t].pin_key() == pin.as_str();
    tabs.iter().find(copy).cloned().expect("a copy")
}

fn blank_folder_tab_in(windows: usize) -> Shown {
    let mut w = World::new();
    let window = w.open();
    w.open_tab(&window, FRONT);
    let page = w.act(blank_tab(&window)).tab.unwrap();
    let group = pin_group(&mut w, vec![page.clone()]);
    let copies = (1..windows)
        .map(|_| {
            let other = w.open();
            w.open_tab(&other, FRONT);
            copy_in(&w, &other, &page)
        })
        .collect();
    Shown {
        w,
        window,
        page,
        copies,
        group,
    }
}

fn is_open(w: &World, url: &str) -> bool {
    w.state.tabs.values().any(|t| t.url == url)
}

fn times_listed(w: &World, url: &str) -> usize {
    let closed = w.state.closed.snapshots();
    closed.filter(|t| t.url == url).count()
}

fn sleep(w: &mut World, tab: &TabId) {
    w.act(Action::SleepTabs {
        tabs: vec![tab.clone()],
    });
    assert!(!w.state.tabs[tab].page.has_page());
}

#[test]
fn blank_copies_take_over_the_page_of_a_closing_window() {
    for windows in [2, 3] {
        for page_is in ["loaded", "asleep", "restarted"] {
            let case = format!("{windows} windows, page {page_is}");
            let Shown {
                mut w,
                window,
                page,
                copies,
                ..
            } = blank_folder_tab_in(windows);
            load(&mut w, &page, PAGE);
            match page_is {
                "asleep" => sleep(&mut w, &page),
                "restarted" => w.state = reloaded(&w.state, w.now + 1),
                _ => {}
            }
            let history = w.state.tabs[&page].history_key();
            for copy in &copies {
                assert_eq!(w.state.tabs[copy].url, "", "{case}");
            }
            let out = w.act(Action::CloseWindow { window });
            check_invariants(&w.state);
            for copy in &copies {
                let tab = &w.state.tabs[copy];
                assert_eq!(tab.url, PAGE, "{case}");
                assert_eq!(tab.title, "Found", "{case}");
                assert!(!tab.page.has_page(), "{case}: loads only when clicked");
                assert_eq!(tab.page.pending_restore(), Some(history.as_str()), "{case}");
                assert!(out.changes.tabs.contains(copy), "{case}");
            }
            assert_eq!(times_listed(&w, PAGE), 0, "{case}: open, so not listed");
            let again = reloaded(&w.state, w.now + 1);
            let kept = again.tabs.values().filter(|t| t.url == PAGE).count();
            assert_eq!(kept, windows - 1, "{case}");
        }
    }
}

#[test]
fn the_page_stays_open_whichever_copy_is_opened_first() {
    for order in [[0, 1], [1, 0]] {
        for loads in [false, true] {
            let case = format!("order {order:?}, loads {loads}");
            let Shown {
                mut w,
                window,
                page,
                copies,
                ..
            } = blank_folder_tab_in(3);
            load(&mut w, &page, PAGE);
            w.act(Action::CloseWindow { window });
            for n in order {
                let shown = w.state.tabs[&copies[n]].window_id.clone();
                w.act(Action::ActivateTab {
                    tab: copies[n].clone(),
                });
                let tab = copy_in(&w, &shown, &page);
                assert_eq!(w.state.tabs[&tab].url, PAGE, "{case}");
                if loads {
                    load(&mut w, &tab, PAGE);
                }
                check_invariants(&w.state);
                assert!(is_open(&w, PAGE), "{case}");
                assert_eq!(times_listed(&w, PAGE), 0, "{case}");
            }
        }
    }
}

#[test]
fn reopening_the_closed_window_comes_first_and_the_page_is_listed_nowhere() {
    let Shown {
        mut w,
        window,
        page,
        copies,
        ..
    } = blank_folder_tab_in(2);
    load(&mut w, &page, PAGE);
    w.act(Action::CloseWindow { window });
    assert_eq!(w.state.windows.len(), 1);
    w.act(Action::ReopenClosed { window: None });
    check_invariants(&w.state);
    assert_eq!(w.state.windows.len(), 2);
    assert_eq!(w.state.tabs[&copies[0]].url, PAGE);
    assert_eq!(times_listed(&w, PAGE), 0);
}

#[test]
fn a_group_closed_after_the_page_was_taken_over_lists_it_once() {
    let Shown {
        mut w,
        window,
        page,
        copies,
        ..
    } = blank_folder_tab_in(3);
    load(&mut w, &page, PAGE);
    w.act(Action::CloseWindow { window });
    let group = w.state.group_of(copies[0].as_str()).unwrap().id.clone();
    w.act(Action::CloseGroup { group });
    check_invariants(&w.state);
    assert!(!is_open(&w, PAGE));
    assert_eq!(times_listed(&w, PAGE), 1);
}

#[test]
fn a_hidden_copy_takes_the_page_and_the_one_on_screen_stays_blank() {
    let Shown {
        mut w,
        window,
        page,
        copies,
        ..
    } = blank_folder_tab_in(3);
    w.act(Action::ActivateTab {
        tab: copies[0].clone(),
    });
    load(&mut w, &page, PAGE);
    w.act(Action::CloseWindow { window });
    check_invariants(&w.state);
    assert_eq!(w.state.tabs[&copies[0]].url, "");
    assert_eq!(w.state.tabs[&copies[1]].url, PAGE);
    assert_eq!(times_listed(&w, PAGE), 0);
}

#[test]
fn a_blank_pane_beside_the_tab_in_front_stays_blank() {
    let mut w = World::new();
    let one = w.open();
    w.open_tab(&one, FRONT);
    let blank = w.act(blank_tab(&one)).tab.unwrap();
    let side = w.open_tab(&one, "https://side.example/");
    pin_group(&mut w, vec![blank.clone(), side.clone()]);
    w.act(Action::SplitTabs {
        tabs: vec![side.clone(), blank.clone()],
        orientation: Orientation::Vertical,
    });
    let two = w.open();
    let (pane, front) = (copy_in(&w, &two, &blank), copy_in(&w, &two, &side));
    w.act(Action::ActivateTab { tab: front });
    assert!(w.state.split_of(pane.as_str()).is_some());
    assert_ne!(w.active(&two), pane);
    load(&mut w, &blank, PAGE);
    assert_eq!(w.state.tabs[&pane].pinned_url.as_deref(), Some(PAGE));
    assert_eq!(w.state.tabs[&pane].url, "");
    w.act(Action::CloseWindow { window: one });
    check_invariants(&w.state);
    assert_eq!(w.state.tabs[&pane].url, "", "the pane is on screen");
    assert_eq!(times_listed(&w, PAGE), 1);
}

#[test]
fn a_window_on_its_own_page_keeps_every_copy_as_it_is() {
    for other_is in ["loaded", "asleep", "restarted"] {
        for order in [[0, 1], [1, 0]] {
            let case = format!("other page {other_is}, order {order:?}");
            let Shown {
                mut w,
                window,
                page,
                copies,
                ..
            } = blank_folder_tab_in(3);
            load(&mut w, &page, PAGE);
            sleep(&mut w, &page);
            load(&mut w, &copies[0], OTHER);
            match other_is {
                "asleep" => sleep(&mut w, &copies[0]),
                "restarted" => w.state = reloaded(&w.state, w.now + 1),
                _ => assert!(w.state.tabs[&copies[0]].page.has_page()),
            }
            let url = |w: &World, tab: &TabId| w.state.tabs[tab].url.clone();
            let before: Vec<String> = [&page, &copies[0], &copies[1]].map(|t| url(&w, t)).to_vec();
            assert_eq!(before, [PAGE, OTHER, ""], "{case}");
            let kept = [&copies[0], &copies[1]].map(|t| w.state.tabs[t].clone());
            w.act(Action::CloseWindow { window });
            check_invariants(&w.state);
            for was in &kept {
                let now = &w.state.tabs[&was.id];
                assert_eq!((&now.url, &now.page), (&was.url, &was.page), "{case}");
            }
            assert_eq!(times_listed(&w, PAGE), 0, "{case}");
            for n in order {
                w.act(Action::ActivateTab {
                    tab: copies[n].clone(),
                });
                check_invariants(&w.state);
                assert!(is_open(&w, OTHER), "{case}");
            }
        }
    }
}

#[test]
fn without_a_home_address_every_copy_and_every_other_pin_stays_as_it_is() {
    let rows = [
        "https://row.example/1",
        "https://row.example/2",
        "https://row.example/3",
    ];
    let mut w = World::new();
    let one = w.open();
    let row = w.open_tab(&one, "https://row.example/");
    w.set_pin(&row, Some(TabPin::Row));
    let pin = w.open_tab(&one, "https://pin.example/");
    pin_group(&mut w, vec![pin.clone()]);
    let windows = [one, w.open(), w.open()];
    let on_screen = copy_in(&w, &windows[1], &pin);
    w.act(Action::ActivateTab { tab: on_screen });
    let mut kept = Vec::new();
    for (n, window) in windows.iter().enumerate() {
        let page = if n == 0 { PAGE } else { "" };
        for (pin, url) in [(&row, rows[n]), (&pin, page)] {
            let copy = copy_in(&w, window, pin);
            let tab = Arc::make_mut(&mut w.state.tabs).get_mut(&copy).unwrap();
            let tab = Arc::make_mut(tab);
            tab.url = url.to_owned();
            tab.page.kind = PageKind::Asleep;
            if tab.pin.is_none() {
                tab.pinned_url = None;
            }
            if n > 0 {
                kept.push((copy, url));
            }
        }
    }
    w.state = w.state.clone().settled_after(&w.state, w.now, &w.ids);
    let [closing, ..] = windows;
    w.act(Action::CloseWindow { window: closing });
    check_invariants(&w.state);
    for (copy, url) in kept {
        assert_eq!(w.state.tabs[&copy].url, url);
    }
    assert_eq!(times_listed(&w, PAGE), 1);
    assert_eq!(times_listed(&w, rows[0]), 1);
}

#[test]
fn taking_a_page_over_is_not_an_edit_of_the_pin() {
    let Shown {
        mut w,
        window,
        page,
        copies,
        group,
    } = blank_folder_tab_in(3);
    load(&mut w, &page, PAGE);
    w.act(Action::RenameTab {
        tab: page,
        title: Some("Mine".into()),
    });
    let name = w.state.groups[&group].name.clone();
    let looks = |w: &World| {
        let tabs = copies.iter().map(|c| &w.state.tabs[c]);
        tabs.map(|t| {
            let title = t.custom_title.clone();
            (t.pin_key().to_owned(), t.pinned_url.clone(), title)
        })
        .collect::<Vec<_>>()
    };
    let before = looks(&w);
    w.act(Action::CloseWindow { window });
    assert_eq!(looks(&w), before);
    for copy in &copies {
        assert_eq!(w.state.tabs[copy].url, PAGE);
        assert_eq!(w.state.group_of(copy.as_str()).unwrap().name, name);
    }
}

#[test]
fn new_tab_in_a_pinned_group_outlives_its_window_as_in_the_app() {
    const BASE: &str = "https://base.example/";
    for restart in [false, true] {
        let mut w = World::new();
        let a = w.open();
        let base = w.open_tab(&a, BASE);
        w.open_tab(&a, FRONT);
        let group = pin_group(&mut w, vec![base]);
        let b = w.open();
        let own = w.act(blank_tab(&a)).tab.unwrap();
        w.act(Action::AddToGroup {
            group,
            tabs: vec![own.clone()],
        });
        load(&mut w, &own, PAGE);
        let copy = copy_in(&w, &b, &own);
        assert_eq!(w.state.tabs[&copy].url, "");
        assert_eq!(w.state.tabs[&copy].pinned_url.as_deref(), Some(PAGE));
        w.act(Action::CloseWindow { window: a });
        if restart {
            w.state = reloaded(&w.state, w.now + 1);
        }
        check_invariants(&w.state);
        assert_eq!(w.state.tabs[&copy].url, PAGE);
        assert!(w.urls(&b).contains(&BASE.to_owned()));
        w.act(Action::ActivateTab { tab: copy.clone() });
        let clicked = &w.state.tabs[&copy];
        assert_eq!(clicked.url, PAGE);
        assert!(!clicked.page.is_asleep(), "a click wakes it");
        assert_eq!(clicked.page.pending_restore(), Some(own.as_str()));
    }
}

#[test]
fn a_page_outlives_all_windows_when_its_own_closes_first() {
    for restart in [true, false] {
        let Shown {
            mut w,
            window,
            page,
            copies,
            ..
        } = blank_folder_tab_in(2);
        load(&mut w, &page, PAGE);
        let other = w.state.tabs[&copies[0]].window_id.clone();
        for window in [window, other] {
            w.act(Action::CloseWindow { window });
        }
        assert!(w.state.windows.is_empty());
        if restart {
            w.state = reloaded(&w.state, w.now + 1);
        }
        let new = w.open();
        check_invariants(&w.state);
        assert!(w.urls(&new).contains(&PAGE.to_owned()), "restart {restart}");
    }
}

#[test]
fn private_and_normal_windows_never_share_a_page() {
    const PRIVATE: &str = "https://private.example/";
    for private_first in [true, false] {
        let Shown {
            mut w,
            window,
            page,
            copies,
            ..
        } = blank_folder_tab_in(2);
        let private = Action::OpenWindow {
            kind: WindowKind::Incognito,
            profile: None,
            url: None,
            frame: None,
        };
        let private = w.act(private).window.unwrap();
        let secret = w.open_tab(&private, PRIVATE);
        load(&mut w, &page, PAGE);
        if private_first {
            w.act(Action::CloseWindow { window: private });
            assert!(!w.state.tabs.contains_key(&secret));
            assert_eq!(w.state.tabs[&copies[0]].url, "");
            w.act(Action::CloseWindow { window });
        } else {
            w.act(Action::CloseWindow { window });
            let shown = w.urls(&private);
            assert!(shown.contains(&PRIVATE.to_owned()));
            assert!(!shown.contains(&PAGE.to_owned()));
            w.act(Action::CloseWindow { window: private });
        }
        assert_eq!(w.state.tabs[&copies[0]].url, PAGE);
        let saved = w.state.to_session_value().to_string();
        assert!(!saved.contains(PRIVATE), "private first {private_first}");
    }
}
