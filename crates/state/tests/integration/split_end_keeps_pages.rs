use crate::common::{World, check_invariants, pages_taken_from_the_front, reloaded};
use state::actions::{Action, PageUpdate, ProfilePatch, Topics};
use state::ids::{ProfileId, TabId, WindowId};
use state::model::{Orientation, PageKind, TabPin};
use state::splits::SplitSide;
use std::sync::Arc;

const HOME: &str = "https://home.example/";
const FRONT: &str = "https://front.example/";
const LEAVE: &str = "https://leave.example/";
const A: &str = "https://a.example/page";
const B: &str = "https://b.example/page";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Row,
    TopApp,
    FolderTab,
}

const KINDS: [Kind; 3] = [Kind::Row, Kind::TopApp, Kind::FolderTab];

#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    Exit,
    Remove,
    CloseOtherHalf,
    CloseOtherHalfWhileActive,
}

struct App {
    w: World,
    one: WindowId,
    two: WindowId,
    pin: TabId,
    leave: TabId,
}

fn page(tab: &TabId, url: &str) -> Action {
    Action::UpdatePage {
        tab: tab.clone(),
        update: PageUpdate {
            url: Some(url.into()),
            loading: Some(false),
            ..PageUpdate::default()
        },
    }
}

impl App {
    fn started(kind: Kind) -> App {
        let mut w = World::new();
        let one = w.open();
        let pin = w.open_tab(&one, HOME);
        w.open_tab(&one, FRONT);
        match kind {
            Kind::Row => drop(w.set_pin(&pin, Some(TabPin::Row))),
            Kind::TopApp => drop(w.set_pin(&pin, Some(TabPin::TILE))),
            Kind::FolderTab => drop(w.act(Action::GroupTabs {
                tabs: vec![pin.clone()],
                name: "Docs".into(),
                pinned: true,
            })),
        }
        let two = w.open();
        let leave = w.open_tab(&two, LEAVE);
        w.state = reloaded(&w.state, w.now + 1);
        App {
            w,
            one,
            two,
            pin,
            leave,
        }
    }

    fn copy(&self, window: &WindowId) -> TabId {
        let mut tabs = self.w.order(window).into_iter();
        let copy = tabs.find(|t| self.w.state.tabs[t].pin_key() == self.pin.as_str());
        copy.expect("every window has the pin")
    }

    fn load(&mut self, tab: &TabId) {
        let now = &self.w.state.tabs[tab];
        if !now.page.has_page() {
            let url = now.url.clone();
            self.w.act(page(tab, &url));
        }
    }

    fn focus(&mut self, window: &WindowId) {
        let window = window.clone();
        self.w.act(Action::FocusWindow { window });
    }

    fn click(&mut self, window: &WindowId) -> TabId {
        self.focus(window);
        let tab = self.copy(window);
        self.w.act(Action::ActivateTab { tab });
        let tab = self.copy(window);
        self.load(&tab);
        tab
    }

    fn go(&mut self, window: &WindowId, url: &str) -> TabId {
        let tab = self.click(window);
        self.w.act(page(&tab, url));
        tab
    }

    fn split_in_window_two(&mut self, url: &str) -> TabId {
        let two = self.two.clone();
        let half = self.click(&two);
        self.w.act(Action::OpenSplitPane {
            window: two.clone(),
            side: SplitSide::Right,
            url: None,
        });
        self.w.act(Action::ReplaceSplitPane {
            pane: self.w.active(&two),
            tab: self.leave.clone(),
        });
        self.load(&self.leave.clone());
        let tab = half.clone();
        self.w.act(Action::ActivateTab { tab });
        self.w.act(page(&half, url));
        half
    }

    fn load_split_of(&mut self, tab: &TabId) {
        let split = self.w.state.split_of(tab.as_str()).cloned();
        for pane in split.map(|s| s.tab_ids()).unwrap_or_default() {
            self.load(&pane);
        }
    }

    fn on_two_pages(kind: Kind, activated_last: usize) -> (App, [TabId; 2]) {
        let mut p = App::started(kind);
        let half = p.split_in_window_two(B);
        let mine = p.go(&p.one.clone(), A);
        if activated_last == 1 {
            for tab in [p.leave.clone(), half.clone()] {
                p.w.act(Action::ActivateTab { tab });
            }
        }
        (p, [mine, half])
    }

    fn shows_its_page(&self, window: &WindowId) -> bool {
        self.w.state.tabs[&self.w.active(window)].page.has_page()
    }

    fn end(&mut self, half: &TabId, how: End) -> Topics {
        let split = self.w.state.split_of(half.as_str()).expect("a split");
        let split = split.id.clone();
        if how == End::CloseOtherHalfWhileActive {
            let tab = self.leave.clone();
            self.w.act(Action::ActivateTab { tab });
        }
        let tab = half.clone();
        let out = self.w.act(match how {
            End::Exit => Action::Unsplit { split },
            End::Remove => Action::RemoveFromSplit { tab },
            _ => Action::CloseTabs {
                tabs: vec![self.leave.clone()],
                last_closes_window: false,
            },
        });
        check_invariants(&self.w.state);
        out.changes.topics
    }

    fn listed(&self) -> Vec<&str> {
        let closed = self.w.state.closed.tabs.iter();
        closed.map(|c| c.tab.url.as_str()).collect()
    }

    fn is_open(&self, url: &str) -> bool {
        let mut tabs = self.w.state.tabs.values();
        tabs.any(|t| t.url == url && t.page.has_page())
    }
}

#[test]
fn the_page_a_split_end_replaces_is_in_recently_closed() {
    for kind in [Kind::Row, Kind::TopApp] {
        for how in [
            End::Exit,
            End::Remove,
            End::CloseOtherHalf,
            End::CloseOtherHalfWhileActive,
        ] {
            for (front, activated_last) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                let why = format!("{kind:?} {how:?}, front {front}, last {activated_last}");
                let (mut p, tabs) = App::on_two_pages(kind, activated_last);
                let window = [&p.one, &p.two][front].clone();
                p.focus(&window);
                let topics = p.end(&tabs[1], how);
                let (stays, left) = ([A, B][front], [A, B][1 - front]);
                let tab = &tabs[1 - front];
                assert!(p.is_open(stays) && !p.is_open(left), "{why}");
                assert!(p.w.state.tabs[&tabs[front]].page.has_page(), "{why}");
                assert_eq!(p.w.active(&window), tabs[front], "{why}");
                assert!(p.shows_its_page(&window), "{why}: only a picture in front");
                assert!(topics.contains(Topics::CLOSED), "{why}");
                let closes = !matches!(how, End::Exit | End::Remove);
                let asked: &[&str] = if closes { &[LEAVE] } else { &[] };
                assert_eq!(p.listed(), [&[left], asked].concat(), "{why}");
                let entry = &p.w.state.closed.tabs[0];
                assert_eq!(entry.tab_id.as_ref(), Some(tab), "{why}");
                assert_eq!((&entry.tab.pin, &entry.tab.pinned_url), (&None, &None));
                for url in asked.iter().chain(&[left]) {
                    p.w.act(Action::ReopenClosed { window: None });
                    let mut tabs = p.w.state.tabs.values();
                    assert!(tabs.any(|t| t.url == *url), "{why}: {url}");
                }
                assert!(p.listed().is_empty(), "{why}");
                check_invariants(&reloaded(&p.w.state, p.w.now));
            }
        }
    }
}

#[test]
fn a_page_seen_in_front_beside_the_active_half_stays_when_the_split_ends() {
    for kind in [Kind::Row, Kind::TopApp] {
        for how in [End::Exit, End::Remove] {
            let (mut p, tabs) = App::on_two_pages(kind, 0);
            p.focus(&p.two.clone());
            let (tab, two) = (p.leave.clone(), p.two.clone());
            p.w.act(Action::ActivateTab { tab });
            let tab = p.w.active(&p.one);
            p.w.act(Action::ActivateTab { tab });
            p.end(&tabs[1], how);
            assert_eq!(p.w.active(&two), p.leave, "{kind:?} {how:?}");
            assert!(p.is_open(B) && !p.is_open(A), "{kind:?} {how:?}");
            assert_eq!(p.listed(), [A], "{kind:?} {how:?}");
        }
    }
}

#[test]
fn the_page_activated_last_stays_if_neither_is_on_screen_in_front() {
    for kind in [Kind::Row, Kind::TopApp] {
        for activated_last in [0, 1] {
            let (mut p, tabs) = App::on_two_pages(kind, activated_last);
            let three = p.w.open();
            p.w.open_tab(&three, "https://three.example/");
            p.focus(&three);
            p.end(&tabs[1], End::Exit);
            let (stays, left) = ([A, B][activated_last], [B, A][activated_last]);
            assert!(p.is_open(stays) && !p.is_open(left), "{kind:?}: {stays}");
            assert_eq!(p.listed(), [left], "{kind:?}");
        }
    }
}

#[test]
fn sharing_top_apps_keeps_the_page_on_screen_in_front() {
    let share = |w: &mut World, profile: &ProfileId, on: bool| {
        w.act(Action::UpdateProfile {
            profile: profile.clone(),
            patch: ProfilePatch {
                share_top_apps: Some(on),
                ..ProfilePatch::default()
            },
        });
    };
    for front in [0, 1] {
        for activated_last in [0, 1] {
            let mut w = World::new();
            let windows = [w.open(), w.open()];
            let home = w.default_profile();
            let work = w.create_profile("Work");
            w.act(Action::ShareProfileData {
                profile: work.clone(),
                with: home.clone(),
            });
            share(&mut w, &home, true);
            share(&mut w, &work, true);
            w.act(Action::SwitchProfile {
                window: windows[1].clone(),
                profile: work.clone(),
            });
            let app = w.tab_in(&windows[0], &home, HOME);
            w.set_pin(&app, Some(TabPin::TILE));
            share(&mut w, &work, false);
            for at in [1 - activated_last, activated_last] {
                let shown = w.state.windows[&windows[at]].profile_id.clone();
                let mut tabs = w.order(&windows[at]).into_iter();
                let tab = tabs.find(|t| {
                    let tab = &w.state.tabs[t];
                    tab.pin_key() == app.as_str() && tab.profile_id == shown
                });
                let tab = tab.expect("a copy in both profiles");
                w.act(Action::ActivateTab { tab });
                let tab = w.active(&windows[at]);
                w.act(page(&tab, [A, B][at]));
            }
            let window = windows[front].clone();
            w.act(Action::FocusWindow { window });
            share(&mut w, &work, true);
            let why = format!("front {front}, last {activated_last}");
            let shown = &w.state.tabs[&w.active(&windows[front])];
            assert!(shown.page.has_page(), "{why}");
            assert_eq!(shown.url, [A, B][front], "{why}");
            let listed: Vec<&str> = w.state.closed.snapshots().map(|t| &*t.url).collect();
            assert_eq!(listed, [[A, B][1 - front]], "{why}");
            check_invariants(&w.state);
        }
    }
}

#[test]
fn the_front_check_sees_a_page_taken_away_but_not_one_torn_off_into_the_new_front_window() {
    for kind in [Kind::Row, Kind::TopApp] {
        let (mut p, [mine, half]) = App::on_two_pages(kind, 0);
        p.focus(&p.two.clone());
        let mut after = p.w.state.clone();
        let tab = Arc::make_mut(&mut after.tabs).get_mut(&half).unwrap();
        Arc::make_mut(tab).page.kind = PageKind::Frozen {
            holder: mine.clone(),
        };
        let taken = pages_taken_from_the_front(&p.w.state, &after);
        assert_eq!(taken, [half], "{kind:?}");

        let one = p.one.clone();
        p.focus(&one);
        let before = p.w.state.clone();
        let tabs = vec![mine];
        p.w.act(Action::TearOffTabs { tabs, frame: None });
        let front = p.w.state.focus_order[0].clone();
        assert!(front != one && p.shows_its_page(&front), "{kind:?}");
        assert!(!p.shows_its_page(&one), "{kind:?}: only a picture behind");
        let taken = pages_taken_from_the_front(&before, &p.w.state);
        assert!(taken.is_empty(), "{kind:?}: {taken:?}");
    }
}

#[test]
fn tearing_the_other_half_off_keeps_the_page_that_was_in_front() {
    for kind in [Kind::Row, Kind::TopApp] {
        let (mut p, [_, half]) = App::on_two_pages(kind, 0);
        let two = p.two.clone();
        p.focus(&two);
        let tabs = vec![p.leave.clone()];
        p.w.act(Action::TearOffTabs { tabs, frame: None });
        check_invariants(&p.w.state);
        let front = p.w.state.focus_order[0].clone();
        assert_ne!(front, two, "{kind:?}: the new window is in front");
        assert_eq!(p.w.active(&two), half, "{kind:?}");
        assert!(p.shows_its_page(&two) && p.shows_its_page(&front));
        assert!(p.is_open(B) && !p.is_open(A), "{kind:?}");
        assert_eq!(p.listed(), [A], "{kind:?}");
    }
}

#[test]
fn a_click_on_a_pinned_tab_still_moves_its_page_to_that_window() {
    for kind in KINDS {
        let mut p = App::started(kind);
        let page_tab = p.go(&p.one.clone(), A);
        for window in [p.two.clone(), p.one.clone(), p.two.clone()] {
            p.focus(&window);
            let tab = p.copy(&window);
            p.w.act(Action::ActivateTab { tab });
            assert_eq!(
                p.w.active(&window),
                page_tab,
                "{kind:?}: the same tab moves"
            );
            let pin = p.pin.as_str();
            let copies = p.w.state.tabs.values().filter(|t| t.pin_key() == pin);
            let pages = copies.filter(|t| t.page.has_page()).count();
            assert_eq!(pages, 1, "{kind:?}: one page, not loaded again");
            assert!(p.listed().is_empty(), "{kind:?}");
        }
    }
}

#[test]
fn a_folder_tab_loses_no_page_whether_its_split_ends_in_one_window_or_in_both() {
    for loaded_in_window_one in [true, false] {
        for how in [End::Exit, End::Remove] {
            let why = format!("both halves loaded in window one: {loaded_in_window_one}, {how:?}");
            let mut p = App::started(Kind::FolderTab);
            let half = p.split_in_window_two(B);
            let mine = p.go(&p.one.clone(), A);
            if loaded_in_window_one {
                p.load_split_of(&mine);
            }
            p.end(&half, how);
            assert!(p.w.state.split_of(mine.as_str()).is_none(), "{why}");
            assert!(p.w.state.split_of(half.as_str()).is_none(), "{why}");
            assert!(p.is_open(A), "{why}");
            assert!(!p.is_open(B), "{why}");
            assert_eq!(p.listed(), [B], "{why}");
            p.w.act(Action::ReopenClosed { window: None });
            let mut tabs = p.w.state.tabs.values();
            let back = tabs.find(|t| t.url == B).expect("the page is back");
            assert!(!p.w.state.in_pinned_container(back.id.as_str()), "{why}");
        }
    }
}

impl App {
    fn drag_into_split(&mut self, onto: &TabId) {
        self.w.act(Action::DropIntoSplit {
            tab: self.leave.clone(),
            anchor: onto.clone(),
            side: SplitSide::Right,
        });
        self.load(&self.leave.clone());
    }

    fn splits_in(&self, window: &WindowId) -> usize {
        let splits = self.w.state.splits.values();
        splits.filter(|v| v.window_id == *window).count()
    }
}

#[test]
fn a_split_with_a_dragged_tab_ends_in_every_window_and_loses_no_page() {
    for kind in KINDS {
        for how in [End::Exit, End::Remove] {
            for loaded_in_window_one in [true, false] {
                let why = format!("{kind:?}, {how:?}, loaded: {loaded_in_window_one}");
                let mut p = App::started(kind);
                let two = p.two.clone();
                let half = p.go(&two, B);
                p.drag_into_split(&half);
                let shared = usize::from(kind != Kind::TopApp);
                assert_eq!(p.splits_in(&p.one), shared, "{why}: as before");
                let mine = p.go(&p.one.clone(), A);
                if loaded_in_window_one {
                    p.load_split_of(&mine);
                }
                p.focus(&two);
                p.end(&half, how);
                assert_eq!(p.splits_in(&p.one), 0, "{why}");
                assert_eq!(p.splits_in(&p.two), 0, "{why}");
                for url in [A, B, LEAVE] {
                    assert!(p.is_open(url) || p.listed().contains(&url), "{why}: {url}");
                }
                assert!(p.is_open(B), "{why}: the page where it ended stays");
                assert!(!p.is_open(A), "{why}: one page for each pinned tab");
                assert_eq!(p.listed(), [A], "{why}");
            }
        }
    }
}

impl App {
    fn copy_of(&self, key: &TabId, window: &WindowId) -> TabId {
        let mut tabs = self.w.order(window).into_iter();
        let copy = tabs.find(|t| self.w.state.tabs[t].pin_key() == key.as_str());
        copy.expect("every window has the pin")
    }

    fn pinned(&mut self, url: &str, pin: TabPin) -> TabId {
        let one = self.one.clone();
        self.focus(&one);
        let tab = self.w.open_tab(&one, url);
        self.w.set_pin(&tab, Some(pin));
        self.w.act(Action::ActivateTab { tab: tab.clone() });
        self.load(&tab);
        tab
    }
}

#[test]
fn a_split_of_a_pinned_and_an_ordinary_tab_stays_when_a_shared_one_ends() {
    let mut p = App::started(Kind::FolderTab);
    let (one, two) = (p.one.clone(), p.two.clone());
    let row = p.pinned("https://row.example/", TabPin::Row);
    p.w.act(Action::OpenSplitPane {
        window: one.clone(),
        side: SplitSide::Right,
        url: Some("https://beside.example/".into()),
    });
    assert_eq!([p.splits_in(&one), p.splits_in(&two)], [1, 0]);
    let half = p.go(&two, B);
    p.drag_into_split(&half);
    p.end(&half, End::Exit);
    assert!(p.w.state.split_of(row.as_str()).is_some());
    assert_eq!([p.splits_in(&one), p.splits_in(&two)], [1, 0]);
}

#[test]
fn a_split_with_a_top_app_stays_when_the_top_app_is_unpinned_elsewhere() {
    let mut p = App::started(Kind::Row);
    let (one, two) = (p.one.clone(), p.two.clone());
    let app = p.pinned("https://app.example/", TabPin::TILE);
    let tabs = vec![app.clone(), p.copy(&one)];
    p.w.act(Action::SplitTabs {
        tabs,
        orientation: Orientation::Horizontal,
    });
    p.load_split_of(&app);
    assert_eq!([p.splits_in(&one), p.splits_in(&two)], [1, 0]);
    p.focus(&two);
    let copy = p.copy_of(&app, &two);
    p.w.set_pin(&copy, None);
    assert!(
        p.w.state.tabs[&app].pin.is_none(),
        "it left the pins here too"
    );
    assert!(p.w.state.split_of(app.as_str()).is_some());
    check_invariants(&p.w.state);
}

#[test]
fn a_shared_split_stays_a_split_when_both_halves_are_unpinned_elsewhere() {
    let mut p = App::started(Kind::Row);
    let (one, two) = (p.one.clone(), p.two.clone());
    let half = p.go(&two, B);
    p.drag_into_split(&half);
    let mine = p.go(&one, A);
    p.load_split_of(&mine);
    p.focus(&two);
    p.w.act(Action::PinTabs {
        tabs: vec![half.clone()],
        pin: None,
    });
    assert!(p.w.state.tabs[&mine].pin.is_none());
    assert_eq!([p.splits_in(&one), p.splits_in(&two)], [1, 1]);
    check_invariants(&p.w.state);
}

#[test]
fn a_page_that_is_open_or_at_home_or_blank_gets_no_entry() {
    for kind in [Kind::Row, Kind::TopApp] {
        for (page, why) in [
            (A, "still open"),
            (HOME, "its pinned address"),
            ("about:blank", "a blank page"),
        ] {
            let mut p = App::started(kind);
            let half = p.split_in_window_two(page);
            p.go(&p.one.clone(), A);
            p.end(&half, End::Exit);
            assert!(p.listed().is_empty(), "{kind:?}: {why}");
        }
    }
}

#[test]
fn a_page_at_home_is_listed_once_if_the_page_that_stays_is_blank() {
    for kind in [Kind::Row, Kind::TopApp] {
        for (stays, listed) in [("", &[HOME][..]), ("about:blank", &[HOME]), (B, &[])] {
            let why = format!("{kind:?}: {stays:?} stays");
            let mut p = App::started(kind);
            p.go(&p.one.clone(), HOME);
            let half = p.split_in_window_two(stays);
            assert!(p.is_open(HOME) && p.is_open(stays), "{why}");
            p.end(&half, End::Exit);
            assert!(!p.is_open(HOME) && p.is_open(stays), "{why}");
            assert_eq!(p.listed(), listed, "{why}");
            if !listed.is_empty() {
                p.w.act(Action::ReopenClosed { window: None });
                let mut tabs = p.w.state.tabs.values();
                assert!(tabs.any(|t| t.url == HOME && t.pin.is_none()), "{why}");
                assert!(p.listed().is_empty(), "{why}");
            }
        }
    }
}

#[test]
fn a_page_replaced_again_is_listed_once_though_the_copies_traded_places() {
    const C: &str = "https://c.example/page";
    for kind in [Kind::Row, Kind::TopApp] {
        let mut p = App::started(kind);
        let mut halves = Vec::new();
        for (page, listed) in [(B, &[B][..]), (B, &[B]), (C, &[B, C])] {
            let half = p.split_in_window_two(page);
            p.go(&p.one.clone(), A);
            p.end(&half, End::Exit);
            assert_eq!(p.listed(), listed, "{kind:?}");
            halves.push(half);
        }
        assert_ne!(halves[0], halves[1], "{kind:?}: the copies traded places");
    }
}

#[test]
fn a_page_that_opens_beside_an_open_one_gets_no_entry() {
    for kind in KINDS {
        let mut p = App::started(kind);
        p.go(&p.two.clone(), B);
        let tabs = vec![p.copy(&p.two)];
        p.w.act(Action::SleepTabs { tabs });
        p.go(&p.one.clone(), A);
        let copy = p.copy(&p.two);
        p.w.act(page(&copy, "https://new.example/"));
        assert!(p.is_open(A) && p.listed().is_empty(), "{kind:?}");
    }
}

#[test]
fn an_ordinary_day_with_two_windows_makes_no_entry() {
    for kind in KINDS {
        for shared_tabs in [false, true] {
            let mut p = App::started(kind);
            p.w.set_setting("shareTabsAcrossWindows", shared_tabs);
            for step in 0..60 {
                let window = [&p.one, &p.two][step * 7 % 5 % 2].clone();
                match step % 4 {
                    0 | 2 => drop(p.click(&window)),
                    1 => drop(p.go(&window, &format!("https://day.example/{step}"))),
                    _ => {
                        let mut tabs = p.w.order(&window).into_iter();
                        let regular = tabs.find(|t| !p.w.state.in_pinned_container(t.as_str()));
                        let tab = regular.expect("a regular tab");
                        p.w.act(Action::ActivateTab { tab });
                    }
                }
            }
            assert!(p.listed().is_empty(), "{kind:?} {shared_tabs}");
        }
    }
}

#[test]
fn closing_a_pin_and_a_pinned_folder_pane_records_each_closed_page_once() {
    for last_closes_window in [true, false] {
        for order in [&[0_usize, 1][..], &[1, 0], &[0], &[1]] {
            let mut w = World::new();
            let window = w.open();
            let from_folder = w.active(&window);
            let folder = w
                .act(Action::GroupTabs {
                    tabs: vec![from_folder.clone()],
                    name: "Docs".into(),
                    pinned: true,
                })
                .group
                .unwrap();
            w.act(page(&from_folder, A));
            let pin = w.tab_in(&window, &w.default_profile(), B);
            w.act(page(&pin, B));
            w.act(Action::DropIntoSplit {
                tab: from_folder.clone(),
                anchor: pin.clone(),
                side: SplitSide::Right,
            });
            w.set_pin(&pin, Some(TabPin::Row));
            assert!(w.state.split_of(pin.as_str()).is_some());
            assert!(!w.state.in_pinned_container(from_folder.as_str()));
            let panes = [&from_folder, &pin];
            w.act(Action::CloseTabs {
                tabs: order.iter().map(|&i| panes[i].clone()).collect(),
                last_closes_window,
            });
            check_invariants(&w.state);
            let mut recorded: Vec<_> = w
                .state
                .closed
                .snapshots()
                .map(|tab| tab.url.as_str())
                .collect();
            recorded.sort_unstable();
            let mut expected: Vec<_> = order.iter().map(|&i| [A, B][i]).collect();
            expected.sort_unstable();
            assert_eq!(
                recorded, expected,
                "{order:?}, last_closes_window={last_closes_window}"
            );
            if !order.contains(&0) {
                assert_eq!(w.state.groups[&folder].tab_ids, [from_folder]);
            }
            if order.len() == 2 {
                assert_eq!(w.state.windows.is_empty(), last_closes_window);
            }
        }
    }
}
