use crate::common::{World, check_invariants, reloaded};
use state::actions::{Action, NewTab, PageUpdate};
use state::ids::{GroupId, TabId, WindowId};
use state::model::{TabPin, restore_id};
use state::splits::SplitSide;
use std::sync::Arc;

const HOME: &str = "https://home.example/";
const X: &str = "https://x.example/page";
const Y: &str = "https://y.example/page";
const Z: &str = "https://z.example/page";
const FRONT: &str = "https://front.example/";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pin {
    FolderTab,
    Row,
    TopApp,
}

const PINS: [Pin; 3] = [Pin::FolderTab, Pin::Row, Pin::TopApp];

struct Pinned {
    w: World,
    windows: Vec<WindowId>,
    key: TabId,
}

fn group(w: &mut World, tabs: &[&TabId]) -> GroupId {
    let grouped = Action::GroupTabs {
        tabs: tabs.iter().map(|t| (*t).clone()).collect(),
        name: "G".into(),
        pinned: true,
    };
    w.act(grouped).group.expect("a group")
}

fn pin(w: &mut World, tab: &TabId, kind: Pin) {
    match kind {
        Pin::FolderTab => drop(group(w, &[tab])),
        Pin::Row => drop(w.set_pin(tab, Some(TabPin::Row))),
        Pin::TopApp => drop(w.set_pin(tab, Some(TabPin::TILE))),
    }
}

fn copies_in(w: &World, window: &WindowId, key: &TabId) -> Vec<TabId> {
    let tabs = w.state.windows[window].tab_ids.iter();
    let copies = tabs.filter(|t| w.state.tabs[*t].pin_key() == key.as_str());
    copies.cloned().collect()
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

fn visit(w: &mut World, tab: &TabId, url: &str) {
    let window = w.state.tabs[tab].window_id.clone();
    let key = TabId::new(w.state.tabs[tab].pin_key());
    let tab = tab.clone();
    w.act(Action::ActivateTab { tab });
    let shown = copies_in(w, &window, &key)[0].clone();
    load(w, &shown, url);
}

fn leave(w: &mut World, window: &WindowId) {
    let tabs = w.state.windows[window].tab_ids.iter();
    let mut regular = tabs.filter(|t| w.state.tabs[*t].url == FRONT);
    let tab = regular.next().expect("a regular tab").clone();
    w.act(Action::ActivateTab { tab });
}

impl Pinned {
    fn at_home(kind: Pin, windows: usize) -> Pinned {
        let mut w = World::new();
        let first = w.open();
        let key = w.open_tab(&first, HOME);
        w.open_tab(&first, FRONT);
        pin(&mut w, &key, kind);
        let mut all = vec![first];
        for _ in 1..windows {
            let window = w.open();
            w.open_tab(&window, FRONT);
            all.push(window);
        }
        Pinned {
            w,
            windows: all,
            key,
        }
    }

    fn holding(kind: Pin, pages: &[&str]) -> Pinned {
        let mut p = Pinned::at_home(kind, pages.len());
        for (at, page) in pages.iter().enumerate() {
            let tab = p.copy(at);
            visit(&mut p.w, &tab, page);
            leave(&mut p.w, &p.windows[at]);
            let tabs = vec![p.copy(at)];
            p.w.act(Action::SleepTabs { tabs });
        }
        let held: Vec<_> = (0..pages.len())
            .map(|at| p.w.state.tabs[&p.copy(at)].url.clone())
            .collect();
        assert_eq!(held, pages, "{kind:?}");
        p
    }

    fn copy(&self, at: usize) -> TabId {
        copies_in(&self.w, &self.windows[at], &self.key)[0].clone()
    }

    fn close(&mut self, at: usize) {
        close(&mut self.w, &self.windows[at]);
    }
}

fn close(w: &mut World, window: &WindowId) {
    let window = window.clone();
    w.act(Action::CloseWindow { window });
    check_invariants(&w.state);
}

fn listed(w: &World) -> Vec<&str> {
    let mut urls: Vec<_> = w.state.closed.tabs.iter().map(|c| &*c.tab.url).collect();
    urls.sort_unstable();
    urls
}

fn is_open(w: &World, url: &str) -> bool {
    w.state.tabs.values().any(|t| t.url == url)
}

#[test]
fn a_page_only_the_closing_window_had_is_listed_as_a_regular_tab() {
    for kind in PINS {
        for restart in [false, true] {
            for other in [HOME, Y] {
                let case = format!("{kind:?}, other window on {other}, restart {restart}");
                let mut p = Pinned::holding(kind, &[X, other]);
                if restart {
                    p.w.state = reloaded(&p.w.state, p.w.now + 1);
                }
                let (page, kept) = (p.copy(0), p.copy(1));
                p.close(0);
                assert_eq!(listed(&p.w), [X], "{case}");
                let entry = &p.w.state.closed.tabs[0];
                assert_eq!(entry.tab_id.as_ref(), Some(&page), "{case}");
                assert_eq!(entry.tab.title, "Found", "{case}");
                assert_eq!(entry.tab.pin, None, "{case}");
                assert_eq!(entry.tab.pinned_url, None, "{case}");
                assert!(entry.group.is_none(), "{case}");
                assert_eq!(p.w.state.tabs[&kept].url, other, "{case}");
                let id = entry.id.clone();
                p.w.act(Action::RestoreClosed { id, window: None });
                let mut tabs = p.w.state.tabs.values();
                let back = tabs.find(|t| t.url == X).expect("the page is back");
                assert!(!p.w.state.in_pinned_container(back.id.as_str()), "{case}");
            }
        }
    }
}

#[test]
fn a_page_only_one_window_ever_had_survives_whichever_window_closes() {
    for kind in PINS {
        for windows in [2, 3] {
            for restarted in [false, true] {
                for (closing, gone) in [(0, Y), (1, X)] {
                    let mut p = Pinned::at_home(kind, windows);
                    for (at, page) in [(0, Y), (1, X)] {
                        let tab = p.copy(at);
                        visit(&mut p.w, &tab, page);
                        leave(&mut p.w, &p.windows[at]);
                        let tabs = vec![p.copy(at)];
                        p.w.act(Action::SleepTabs { tabs });
                    }
                    if restarted {
                        p.w.state = reloaded(&p.w.state, p.w.now + 1);
                    }
                    let why = format!("{kind:?}, {windows} windows, restarted {restarted}, {gone}");
                    p.close(closing);
                    assert_eq!(listed(&p.w), [gone], "{why}");
                    for _ in 0..2 {
                        p.w.act(Action::ReopenClosed { window: None });
                    }
                    assert!(is_open(&p.w, X) && is_open(&p.w, Y), "{why}");
                    check_invariants(&p.w.state);
                }
            }
        }
    }
}

#[test]
fn a_sleeping_pin_closed_by_hand_with_its_window_is_never_listed_twice() {
    for kind in PINS {
        for windows in [2, 3] {
            for restarted in [false, true] {
                for pin_first in [false, true] {
                    let pages = [Y, X, Z];
                    let mut p = Pinned::holding(kind, &pages[..windows]);
                    if restarted {
                        p.w.state = reloaded(&p.w.state, p.w.now + 1);
                    }
                    let window = p.windows[1].clone();
                    let pinned = p.copy(1);
                    let order = p.w.order(&window);
                    let regular = order.into_iter().filter(|t| *t != pinned);
                    let mut tabs: Vec<TabId> = regular.collect();
                    tabs.insert(if pin_first { 0 } else { tabs.len() }, pinned);
                    p.w.act(Action::CloseTabs {
                        tabs,
                        last_closes_window: true,
                    });
                    let why = format!("{kind:?}, {windows} windows, {restarted}, {pin_first}");
                    assert!(!p.w.state.windows.contains_key(&window), "{why}");
                    let entries = listed(&p.w).iter().filter(|url| **url == X).count();
                    println!("TWICE {why}: {entries}");
                    assert!(entries <= 1, "{why}");
                    check_invariants(&p.w.state);
                }
            }
        }
    }
}

fn click(p: &mut Pinned, at: usize) {
    let tab = p.copy(at);
    p.w.act(Action::ActivateTab { tab });
    let shown = p.copy(at);
    if !p.w.state.tabs[&shown].page.has_page() {
        let url = p.w.state.tabs[&shown].url.clone();
        load(&mut p.w, &shown, &url);
    }
    leave(&mut p.w, &p.windows[at]);
}

fn rest(p: &mut Pinned, restart: bool) {
    if restart {
        p.w.state = reloaded(&p.w.state, p.w.now + 1);
        return;
    }
    let open = p.w.state.tabs.values().filter(|t| t.page.has_page());
    let tabs = open.map(|t| t.id.clone()).collect();
    p.w.act(Action::SleepTabs { tabs });
}

#[test]
fn a_row_left_behind_on_the_other_windows_page_is_listed_in_doubt() {
    for kind in PINS {
        for restart in [false, true] {
            let mut p = Pinned::at_home(kind, 2);
            let tab = p.copy(0);
            visit(&mut p.w, &tab, X);
            leave(&mut p.w, &p.windows[0]);
            click(&mut p, 1);
            click(&mut p, 0);
            rest(&mut p, restart);
            assert_eq!(p.w.state.tabs[&p.copy(1)].url, X, "{kind:?} {restart}");
            let tab = p.copy(0);
            visit(&mut p.w, &tab, Y);
            p.close(1);
            assert_eq!(listed(&p.w), [X], "{kind:?} {restart}");
        }
    }
}

#[test]
fn a_tab_that_had_a_page_of_its_own_once_is_listed_in_doubt() {
    for kind in PINS {
        for restart in [false, true] {
            let mut p = Pinned::holding(kind, &[X, Z]);
            for at in [0, 1, 0] {
                click(&mut p, at);
            }
            assert_eq!(listed(&p.w), [Z], "{kind:?} {restart}: replaced by a click");
            for _ in 0..3 {
                rest(&mut p, restart);
            }
            assert_eq!(p.w.state.tabs[&p.copy(1)].url, X, "{kind:?} {restart}");
            let tab = p.copy(0);
            visit(&mut p.w, &tab, Y);
            p.close(1);
            assert_eq!(listed(&p.w), [X, Z], "{kind:?} {restart}");
        }
    }
}

#[test]
fn a_tab_used_since_it_was_opened_and_never_clicked_again_is_listed() {
    for kind in PINS {
        for restart in [None, Some(false), Some(true)] {
            let mut w = World::new();
            let windows = vec![w.open(), w.open()];
            w.open_tab(&windows[0], FRONT);
            let key = w.open_tab(&windows[1], HOME);
            pin(&mut w, &key, kind);
            load(&mut w, &key, X);
            w.open_tab(&windows[1], FRONT);
            let mut p = Pinned { w, windows, key };
            if let Some(restart) = restart {
                rest(&mut p, restart);
            }
            p.close(1);
            let there = is_open(&p.w, X) || listed(&p.w) == [X];
            assert!(there, "{kind:?}, restart {restart:?}");
        }
    }
}

#[test]
fn a_page_a_command_opened_in_a_tab_nobody_clicked_is_kept() {
    for kind in PINS {
        for rests in [None, Some(false), Some(true)] {
            let mut p = Pinned::at_home(kind, 2);
            rest(&mut p, false);
            let tab = p.copy(1);
            load(&mut p.w, &tab, X);
            if let Some(restart) = rests {
                rest(&mut p, restart);
            }
            p.close(1);
            let there = is_open(&p.w, X) || listed(&p.w) == [X];
            assert!(there, "{kind:?}, restart {rests:?}");
        }
    }
}

#[test]
fn a_page_opened_in_a_split_is_listed_when_its_window_closes() {
    for kind in PINS {
        for shared_tabs in [false, true] {
            let mut p = Pinned::at_home(kind, 2);
            p.w.set_setting("shareTabsAcrossWindows", shared_tabs);
            let tab = p.copy(1);
            visit(&mut p.w, &tab, HOME);
            let beside = p.w.open_tab(&p.windows[1].clone(), Z);
            p.w.act(Action::DropIntoSplit {
                tab: beside,
                anchor: p.copy(1),
                side: SplitSide::Right,
            });
            let split = copies_in(&p.w, &p.windows[1], &p.key);
            let pane = split
                .iter()
                .find(|t| p.w.state.split_of(t.as_str()).is_some())
                .expect("the pinned tab is in the split")
                .clone();
            p.w.act(Action::ActivateTab { tab: pane.clone() });
            load(&mut p.w, &pane, Y);
            let tab = p.copy(0);
            visit(&mut p.w, &tab, X);
            let why = format!("{kind:?}, shared tabs {shared_tabs}");
            assert!(is_open(&p.w, X) && is_open(&p.w, Y), "{why}");
            p.close(1);
            assert_eq!(listed(&p.w), [Y], "{why}");
            assert!(is_open(&p.w, X), "{why}");
        }
    }
}

#[test]
fn a_window_and_its_pin_page_reopen_before_an_earlier_close_in_the_same_tick() {
    let mut p = Pinned::holding(Pin::Row, &[X, Y]);
    let earlier = p.w.open_tab(&p.windows[1], Z);
    p.w.close(&[&earlier]);
    let window = p.windows[0].clone();
    let w = &mut p.w;
    w.state
        .apply(Action::CloseWindow { window }, w.now, &w.ids)
        .unwrap();
    w.act(Action::ReopenClosed { window: None });
    assert_eq!(w.state.windows.len(), 2);
    w.act(Action::ReopenClosed { window: None });
    assert!(is_open(w, X));
    assert_eq!(listed(w), [Z]);
}

#[test]
fn reopen_brings_the_window_first_and_then_the_page() {
    for kind in PINS {
        let mut p = Pinned::holding(kind, &[X, Y]);
        let page = p.copy(0);
        p.close(0);
        p.w.act(Action::ReopenClosed { window: None });
        check_invariants(&p.w.state);
        assert_eq!(p.w.state.windows.len(), 2, "{kind:?}: the window");
        assert!(!is_open(&p.w, X), "{kind:?}");
        assert_eq!(listed(&p.w), [X], "{kind:?}");
        p.w.act(Action::ReopenClosed { window: None });
        check_invariants(&p.w.state);
        assert_eq!(p.w.state.windows.len(), 2, "{kind:?}");
        let back = p.w.state.tabs.values().find(|t| t.url == X).unwrap();
        assert!(!p.w.state.in_pinned_container(back.id.as_str()), "{kind:?}");
        assert_eq!(back.page.wake, Some(restore_id(&page)), "{kind:?}");
        assert!(listed(&p.w).is_empty(), "{kind:?}");
    }
}

#[test]
fn a_page_that_is_still_open_or_the_pins_home_is_not_listed() {
    for kind in PINS {
        for other in [HOME, Y] {
            let mut p = Pinned::holding(kind, &[HOME, other]);
            p.close(0);
            assert!(listed(&p.w).is_empty(), "{kind:?}: home, other on {other}");
        }
        let mut p = Pinned::holding(kind, &[X, X]);
        p.close(0);
        assert!(listed(&p.w).is_empty(), "{kind:?}: the other copy is on it");
        let mut p = Pinned::holding(kind, &[X, Y]);
        let other = p.windows[1].clone();
        p.w.open_tab(&other, X);
        p.close(0);
        assert!(listed(&p.w).is_empty(), "{kind:?}: a regular tab is on it");
        let mut p = Pinned::at_home(kind, 2);
        let tab = p.copy(0);
        visit(&mut p.w, &tab, X);
        let tab = p.copy(1);
        p.w.act(Action::ActivateTab { tab });
        leave(&mut p.w, &p.windows[1]);
        p.close(1);
        assert!(is_open(&p.w, X), "{kind:?}: the page goes back");
        assert!(listed(&p.w).is_empty(), "{kind:?}: used in turn");
    }
}

#[test]
fn a_home_page_is_listed_only_when_every_copy_left_is_blank() {
    for own_page in [false, true] {
        let mut w = World::new();
        let one = w.open();
        w.open_tab(&one, FRONT);
        let blank = NewTab {
            background: true,
            ..NewTab::default()
        };
        let new = Action::NewTab {
            window: one.clone(),
            tab: blank,
        };
        let page = w.act(new).tab.unwrap();
        group(&mut w, &[&page]);
        let two = w.open();
        let copy = copies_in(&w, &two, &page)[0].clone();
        w.act(Action::ActivateTab { tab: copy.clone() });
        load(&mut w, &page, X);
        assert_eq!(w.state.tabs[&copy].url, "");
        assert_eq!(w.state.tabs[&copy].pinned_url.as_deref(), Some(X));
        if own_page {
            let tabs = vec![page];
            w.act(Action::SleepTabs { tabs });
            load(&mut w, &copy, Y);
        }
        close(&mut w, &one);
        let expected: &[&str] = if own_page { &[] } else { &[X] };
        assert_eq!(
            listed(&w),
            expected,
            "other copy on its own page {own_page}"
        );
    }
}

#[test]
fn each_page_is_listed_once_and_comes_back() {
    let mut w = World::new();
    let one = w.open();
    let homes = [
        "https://a.example/",
        "https://b.example/",
        "https://c.example/",
    ];
    let tabs = homes.map(|url| w.open_tab(&one, url));
    for (tab, kind) in tabs.iter().zip(PINS) {
        pin(&mut w, tab, kind);
    }
    w.open_tab(&one, FRONT);
    let two = w.open();
    for (tab, page) in tabs.iter().zip([X, X, Z]) {
        visit(&mut w, tab, page);
    }
    close(&mut w, &one);
    assert_eq!(listed(&w), [X, Z]);
    w.act(Action::ReopenClosed { window: None });
    while !listed(&w).is_empty() {
        w.act(Action::ReopenClosed { window: None });
        check_invariants(&w.state);
    }
    assert!(is_open(&w, X) && is_open(&w, Z));
    assert!(w.state.windows.contains_key(&two));
}

#[test]
fn closing_the_last_tab_brings_back_its_window_before_the_page() {
    for kind in PINS {
        let mut p = Pinned::holding(kind, &[X, Y]);
        let window = p.windows[0].clone();
        let state = &p.w.state;
        let regular: Vec<TabId> = state.windows[&window]
            .tab_ids
            .iter()
            .filter(|t| !state.in_pinned_container(t.as_str()))
            .cloned()
            .collect();
        p.w.act(Action::CloseTabs {
            tabs: regular,
            last_closes_window: true,
        });
        check_invariants(&p.w.state);
        if p.w.state.windows.contains_key(&window) {
            assert!(listed(&p.w).iter().all(|url| *url != X), "{kind:?}");
            continue;
        }
        assert_eq!(listed(&p.w), [X], "{kind:?}");
        p.w.act(Action::ReopenClosed { window: None });
        check_invariants(&p.w.state);
        assert_eq!(p.w.state.windows.len(), 2, "{kind:?}: the window first");
        let fronts = p.w.state.tabs.values().filter(|t| t.url == FRONT);
        assert_eq!(fronts.count(), 2, "{kind:?}: with the closed tab");
        assert_eq!(listed(&p.w), [X], "{kind:?}: then the page");
    }
}

fn set_home(w: &mut World, tab: &TabId, home: &str) {
    let tab = Arc::make_mut(&mut w.state.tabs).get_mut(tab).unwrap();
    Arc::make_mut(tab).pinned_url = Some(home.into());
}

#[test]
fn a_page_is_home_only_if_a_copy_that_stays_leads_back_to_it() {
    for kind in PINS {
        let mut p = Pinned::holding(kind, &[X, Y]);
        let (closing, stays) = (p.copy(0), p.copy(1));
        set_home(&mut p.w, &closing, X);
        assert_eq!(p.w.state.tabs[&stays].pinned_url.as_deref(), Some(HOME));
        p.close(0);
        assert_eq!(listed(&p.w), [X], "{kind:?}: only its own home");
        let mut p = Pinned::holding(kind, &[X, Y]);
        let stays = p.copy(1);
        set_home(&mut p.w, &stays, X);
        p.close(0);
        assert!(listed(&p.w).is_empty(), "{kind:?}: the other copy's home");
    }
}

#[test]
fn a_page_already_listed_for_the_same_tab_is_not_listed_again() {
    for kind in PINS {
        for last in [X, Z] {
            let mut p = Pinned::holding(kind, &[X, Y]);
            let tab = p.copy(0);
            visit(&mut p.w, &tab, X);
            let closed = p.copy(0);
            p.w.close(&[&closed]);
            assert_eq!(listed(&p.w), [X], "{kind:?}: closed by hand");
            let tab = p.copy(0);
            visit(&mut p.w, &tab, last);
            assert_eq!(p.copy(0), closed, "{kind:?}: the same tab");
            leave(&mut p.w, &p.windows[0]);
            let tabs = vec![p.copy(0)];
            p.w.act(Action::SleepTabs { tabs });
            p.close(0);
            let expected: &[&str] = if last == X { &[X] } else { &[X, Z] };
            assert_eq!(listed(&p.w), expected, "{kind:?}: closed on {last}");
        }
    }
}

#[test]
fn the_only_window_lists_nothing_and_its_pins_follow_their_reopen_setting() {
    for kind in PINS {
        for goes_home in [true, false] {
            for restart in [false, true] {
                for reopens in [false, true] {
                    let case = format!(
                        "{kind:?}, reopens at its pinned address {goes_home}, restart {restart}, reopen {reopens}"
                    );
                    let mut p = Pinned::at_home(kind, 1);
                    if !goes_home {
                        p.w.set_setting("pinnedTabsReopenAtPinnedUrl", false);
                    }
                    let tab = p.copy(0);
                    visit(&mut p.w, &tab, X);
                    p.close(0);
                    assert!(listed(&p.w).is_empty(), "{case}");
                    if restart {
                        p.w.state = reloaded(&p.w.state, p.w.now + 1);
                    }
                    let window = if reopens {
                        p.w.act(Action::ReopenClosed { window: None });
                        p.w.state.window_order[0].clone()
                    } else {
                        p.w.open()
                    };
                    let back = copies_in(&p.w, &window, &p.key);
                    assert_eq!(back.len(), 1, "{case}");
                    let url = &p.w.state.tabs[&back[0]].url;
                    assert_eq!(url, if goes_home { HOME } else { X }, "{case}");
                    assert!(listed(&p.w).is_empty(), "{case}");
                }
            }
        }
    }
}

#[test]
fn another_profiles_window_does_not_make_pins_leave_a_page_behind() {
    for kind in PINS {
        let mut p = Pinned::at_home(kind, 1);
        let work = p.w.create_profile("Work");
        p.w.act(Action::OpenWindow {
            kind: state::windows::WindowKind::Main,
            profile: Some(work),
            url: Some(X.into()),
            frame: None,
        });
        let tab = p.copy(0);
        visit(&mut p.w, &tab, Y);
        p.close(0);
        assert!(listed(&p.w).is_empty(), "{kind:?}: kept with its profile");
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Other {
    Loaded,
    Asleep,
    Restarted,
}

fn page_in_a_and_a_blank_copy_in_b(alone: bool, page_is: Other) -> (World, WindowId) {
    let mut w = World::new();
    let a = w.open();
    let base = w.open_tab(&a, HOME);
    w.open_tab(&a, FRONT);
    let new = Action::NewTab {
        window: a,
        tab: NewTab {
            background: true,
            ..NewTab::default()
        },
    };
    let own = w.act(new).tab.unwrap();
    if alone {
        group(&mut w, &[&own]);
    } else {
        group(&mut w, &[&base, &own]);
    }
    let b = w.open();
    w.open_tab(&b, FRONT);
    load(&mut w, &own, X);
    match page_is {
        Other::Loaded => {}
        Other::Asleep => drop(w.act(Action::SleepTabs {
            tabs: vec![own.clone()],
        })),
        Other::Restarted => w.state = reloaded(&w.state, w.now + 1),
    }
    let copy = &w.state.tabs[&copies_in(&w, &b, &own)[0]];
    assert_eq!(copy.url, "");
    (w, b)
}

fn close_and_reopen_group(w: &mut World, b: &WindowId) -> TabId {
    let groups = w.state.groups.values();
    let mut here = groups.filter(|g| g.window_id == *b);
    let group = here.next().expect("a group").id.clone();
    w.act(Action::CloseGroup { group });
    let window = Some(b.clone());
    w.act(Action::ReopenClosed { window });
    check_invariants(&w.state);
    let groups = w.state.groups.values();
    let mut here = groups.filter(|g| g.window_id == *b);
    let group = here.next().expect("the group is back");
    group.tab_ids.last().unwrap().clone()
}

fn assert_kept_once(w: &World, url: &str, case: &str) {
    let entries = listed(w).iter().filter(|u| **u == url).count();
    let open = is_open(w, url);
    println!("PATH {case}: open {open}, entries {entries}");
    assert_eq!(entries, usize::from(!open), "{case}: open {open}");
}

#[test]
fn a_tab_taken_out_of_a_reopened_group_and_pinned_never_loses_its_page() {
    for page_is in [Other::Loaded, Other::Asleep, Other::Restarted] {
        for restart in [false, true] {
            for loads_first in [false, true] {
                let (mut w, b) = page_in_a_and_a_blank_copy_in_b(false, page_is);
                let tab = close_and_reopen_group(&mut w, &b);
                if loads_first {
                    visit(&mut w, &tab, X);
                }
                let tabs = vec![tab.clone()];
                w.act(Action::RemoveFromGroups { tabs });
                w.set_pin(&tab, Some(TabPin::Row));
                visit(&mut w, &tab, Y);
                if restart {
                    w.state = reloaded(&w.state, w.now + 1);
                }
                close(&mut w, &b);
                let case = format!(
                    "six steps, page {page_is:?}, restart {restart}, loads first {loads_first}"
                );
                assert_kept_once(&w, Y, &case);
            }
        }
    }
}

#[test]
fn a_page_opened_in_a_reopened_group_is_never_lost_with_its_window() {
    for page_is in [Other::Asleep, Other::Restarted] {
        for restart in [false, true] {
            let (mut w, b) = page_in_a_and_a_blank_copy_in_b(true, page_is);
            let tab = close_and_reopen_group(&mut w, &b);
            visit(&mut w, &tab, Y);
            if restart {
                w.state = reloaded(&w.state, w.now + 1);
            }
            close(&mut w, &b);
            let case = format!("four steps, page {page_is:?}, restart {restart}");
            assert_kept_once(&w, Y, &case);
        }
    }
}

struct Day {
    windows: usize,
    closes: usize,
    pins_used: usize,
    pins_loaded: bool,
}

fn entries_after(day: &Day) -> usize {
    const PINNED: usize = 10;
    let mut w = World::new();
    let first = w.open();
    let pins: Vec<TabId> = (0..PINNED)
        .map(|n| w.open_tab(&first, &format!("https://pin-{n}.example/")))
        .collect();
    group(&mut w, &pins.iter().collect::<Vec<_>>());
    w.open_tab(&first, FRONT);
    if !day.pins_loaded {
        w.state = reloaded(&w.state, w.now + 1);
    }
    let mut others: Vec<WindowId> = (1..day.windows).map(|_| w.open()).collect();
    let mut used = 0;
    for _ in 0..day.closes {
        let window = others.pop().unwrap_or_else(|| w.open());
        w.open_tab(&window, FRONT);
        for _ in 0..day.pins_used {
            let copy = copies_in(&w, &window, &pins[used % PINNED])[0].clone();
            let home = w.state.tabs[&copy].pinned_url.clone().unwrap();
            let away = used % 2 == 0;
            let page = if away {
                format!("{home}page-{used}")
            } else {
                home
            };
            visit(&mut w, &copy, &page);
            used += 1;
        }
        close(&mut w, &window);
    }
    w.state.closed.tabs.len()
}

#[test]
fn a_day_adds_one_entry_per_page_no_other_window_took_back() {
    let days = [
        ("one window", 1, 0, 4),
        ("two windows, one closed in the evening", 2, 1, 4),
        ("a second window opened and closed five times", 2, 5, 2),
        ("ten windows, nine closed", 10, 9, 3),
    ];
    for (name, windows, closes, pins_used) in days {
        for pins_loaded in [true, false] {
            let day = Day {
                windows,
                closes,
                pins_used,
                pins_loaded,
            };
            let entries = entries_after(&day);
            let away = (closes * pins_used).div_ceil(2);
            let expected = if pins_loaded { 0 } else { away };
            println!("DAY {name}, pins loaded in the first window {pins_loaded}: {entries}");
            assert_eq!(entries, expected, "{name}, pins loaded {pins_loaded}");
        }
    }
}
