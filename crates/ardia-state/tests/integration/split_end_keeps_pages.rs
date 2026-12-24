use crate::common::{World, check_invariants, reloaded};
use ardia_state::actions::{Action, PageUpdate, Topics};
use ardia_state::ids::{TabId, WindowId};
use ardia_state::model::TabPin;
use ardia_state::splits::SplitSide;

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

    fn click(&mut self, window: &WindowId) -> TabId {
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
            for window_two_in_front in [false, true] {
                let why = format!("{kind:?} {how:?} {window_two_in_front}");
                let mut p = App::started(kind);
                let half = p.split_in_window_two(B);
                let mine = p.go(&p.one.clone(), A);
                if window_two_in_front {
                    let window = p.two.clone();
                    p.w.act(Action::FocusWindow { window });
                }
                let topics = p.end(&half, how);
                let (stays, left, tab) = match how {
                    End::CloseOtherHalfWhileActive => (B, A, mine),
                    _ => (A, B, half),
                };
                assert!(p.is_open(stays) && !p.is_open(left), "{why}");
                assert!(topics.contains(Topics::CLOSED), "{why}");
                let closes = !matches!(how, End::Exit | End::Remove);
                let asked: &[&str] = if closes { &[LEAVE] } else { &[] };
                assert_eq!(p.listed(), [&[left], asked].concat(), "{why}");
                let entry = &p.w.state.closed.tabs[0];
                assert_eq!(entry.tab_id.as_ref(), Some(&tab), "{why}");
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
fn a_folder_tab_loses_no_page_whether_its_split_ends_in_one_window_or_in_both() {
    for stays_in_window_one in [true, false] {
        for how in [End::Exit, End::Remove] {
            let why = format!("{stays_in_window_one} {how:?}");
            let mut p = App::started(Kind::FolderTab);
            let half = p.split_in_window_two(B);
            let mine = p.go(&p.one.clone(), A);
            if stays_in_window_one {
                p.load_split_of(&mine);
            }
            p.end(&half, how);
            let split = p.w.state.split_of(mine.as_str());
            assert_eq!(split.is_some(), stays_in_window_one, "{why}");
            assert!(p.is_open(A), "{why}");
            assert_eq!(p.is_open(B), stays_in_window_one, "{why}");
            let listed: &[&str] = if stays_in_window_one { &[] } else { &[B] };
            assert_eq!(p.listed(), listed, "{why}");
        }
    }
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
