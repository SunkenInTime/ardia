use crate::common::{World, check_invariants, pages_taken_from_the_front, reloaded};
use ardia_state::actions::{Action, PageUpdate, ProfilePatch};
use ardia_state::ids::{ProfileId, TabId, WindowId};
use ardia_state::model::{Orientation, PageKind, TabPin};
use ardia_state::profiles::Profile;
use ardia_state::splits::SplitSide;
use std::sync::Arc;

const HOME: &str = "https://home.example/";
const FRONT: &str = "https://front.example/";
const SIDE: &str = "https://side.example/";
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
enum Way {
    Click,
    Next,
    Previous,
    SplitBeside,
    SplitTabs,
    DropIntoSplit,
    ReplaceSplitPane,
    PutTabInPane,
}

const TAKES_THE_OTHER_PAGE: [Way; 4] = [Way::Click, Way::Next, Way::Previous, Way::SplitBeside];

const KEEPS_ITS_OWN_PAGE: [Way; 4] = [
    Way::SplitTabs,
    Way::DropIntoSplit,
    Way::ReplaceSplitPane,
    Way::PutTabInPane,
];

struct App {
    w: World,
    one: WindowId,
    two: WindowId,
    pin: TabId,
    front: TabId,
}

impl App {
    fn started(kind: Kind) -> App {
        let mut w = World::new();
        let one = w.open();
        let pin = w.open_tab(&one, HOME);
        match kind {
            Kind::Row => drop(w.set_pin(&pin, Some(TabPin::Row))),
            Kind::TopApp => drop(w.set_pin(&pin, Some(TabPin::TILE))),
            Kind::FolderTab => drop(w.act(Action::GroupTabs {
                tabs: vec![pin.clone()],
                name: "Docs".into(),
                pinned: true,
            })),
        }
        w.open_tab(&one, SIDE);
        let front = w.open_tab(&one, FRONT);
        let two = w.open();
        w.open_tab(&two, FRONT);
        App {
            w,
            one,
            two,
            pin,
            front,
        }
    }

    fn copy(&self, window: &WindowId) -> TabId {
        let mut tabs = self.w.order(window).into_iter();
        let copy = tabs.find(|t| self.w.state.tabs[t].pin_key() == self.pin.as_str());
        copy.expect("every window has the pin")
    }

    fn focus(&mut self, window: &WindowId) {
        let window = window.clone();
        self.w.act(Action::FocusWindow { window });
    }

    fn click(&mut self, window: &WindowId) -> TabId {
        self.focus(window);
        let tab = self.copy(window);
        self.w.act(Action::ActivateTab { tab });
        self.copy(window)
    }

    fn go(&mut self, window: &WindowId, url: &str) {
        let tab = self.click(window);
        let update = PageUpdate {
            url: Some(url.into()),
            loading: Some(false),
            ..PageUpdate::default()
        };
        self.w.act(Action::UpdatePage { tab, update });
    }

    fn sleep_in_one(&mut self, url: &str) {
        let one = self.one.clone();
        self.go(&one, url);
        let tab = self.front.clone();
        self.w.act(Action::ActivateTab { tab });
        let tabs = vec![self.copy(&one)];
        self.w.act(Action::SleepTabs { tabs });
    }

    fn on_two_pages(kind: Kind, restarted: bool, asleep: &str, open: &str) -> App {
        let mut p = App::started(kind);
        p.sleep_in_one(asleep);
        if restarted {
            p.w.state = reloaded(&p.w.state, p.w.now + 1);
        }
        let two = p.two.clone();
        p.go(&two, open);
        let copy = &p.w.state.tabs[&p.copy(&p.one)];
        assert_eq!(copy.url, asleep);
        assert!(!copy.page.has_page() && !matches!(copy.page.kind, PageKind::Frozen { .. }));
        assert!(p.is_open(open));
        p
    }

    fn pane_beside_front(&mut self) -> TabId {
        let window = self.one.clone();
        self.w.act(Action::OpenSplitPane {
            window: window.clone(),
            side: SplitSide::Right,
            url: None,
        });
        self.w.active(&window)
    }

    fn step_to_the_pin(&mut self, delta: i32) {
        for _ in 0..self.w.order(&self.one).len() {
            let window = self.one.clone();
            self.w.act(Action::CycleTab { window, delta });
            let shown = &self.w.state.tabs[&self.w.active(&self.one)];
            if shown.pin_key() == self.pin.as_str() {
                return;
            }
        }
        panic!("no step reached the pin");
    }

    fn open(&mut self, way: Way) {
        self.focus(&self.one.clone());
        let tab = self.copy(&self.one);
        let front = self.front.clone();
        let side = SplitSide::Left;
        let action = match way {
            Way::Click => Action::ActivateTab { tab },
            Way::Next => return self.step_to_the_pin(1),
            Way::Previous => return self.step_to_the_pin(-1),
            Way::SplitBeside => Action::SplitBeside { tab, side },
            Way::SplitTabs => Action::SplitTabs {
                tabs: vec![front, tab],
                orientation: Orientation::Horizontal,
            },
            Way::DropIntoSplit => Action::DropIntoSplit {
                tab,
                anchor: front,
                side,
            },
            Way::ReplaceSplitPane => {
                let pane = self.pane_beside_front();
                Action::ReplaceSplitPane { pane, tab }
            }
            Way::PutTabInPane => {
                let pane = self.pane_beside_front();
                Action::PutTabInPane { pane, tab }
            }
        };
        self.w.act(action);
    }

    fn listed(&self) -> Vec<&str> {
        let closed = self.w.state.closed.tabs.iter();
        closed.map(|c| c.tab.url.as_str()).collect()
    }

    fn is_open(&self, url: &str) -> bool {
        let mut tabs = self.w.state.tabs.values();
        tabs.any(|t| t.url == url && t.page.has_page())
    }

    fn is_on_a_tab(&self, url: &str) -> bool {
        self.w.state.tabs.values().any(|t| t.url == url)
    }
}

#[test]
fn the_page_a_pin_was_on_is_listed_when_another_windows_page_replaces_it() {
    for kind in KINDS {
        for restarted in [false, true] {
            for way in TAKES_THE_OTHER_PAGE {
                let why = format!("{kind:?} {way:?}, restarted: {restarted}");
                let mut p = App::on_two_pages(kind, restarted, A, B);
                p.open(way);
                assert!(p.is_open(B) && !p.is_on_a_tab(A), "{why}");
                assert_eq!(p.listed(), [A], "{why}");
                let entry = &p.w.state.closed.tabs[0].tab;
                assert_eq!((&entry.pin, &entry.pinned_url), (&None, &None), "{why}");
                check_invariants(&p.w.state);
                p.w.act(Action::ReopenClosed { window: None });
                let mut tabs = p.w.state.tabs.values();
                let back = tabs.find(|t| t.url == A).expect("the page is back");
                assert!(!p.w.state.in_pinned_container(back.id.as_str()), "{why}");
                assert!(p.listed().is_empty(), "{why}");
                check_invariants(&reloaded(&p.w.state, p.w.now));
            }
        }
    }
}

#[test]
fn the_page_a_pin_was_on_is_listed_when_its_window_shows_its_profile_again() {
    for kind in KINDS {
        let mut p = App::started(kind);
        let (one, two) = (p.one.clone(), p.two.clone());
        let home = p.w.default_profile();
        let work = p.w.create_profile("Work");
        let show = |p: &mut App, profile: &ProfileId| {
            let (window, profile) = (p.one.clone(), profile.clone());
            p.w.act(Action::SwitchProfile { window, profile });
        };
        show(&mut p, &home);
        p.go(&one, A);
        show(&mut p, &work);
        let tabs = vec![p.copy(&one)];
        p.w.act(Action::SleepTabs { tabs });
        p.go(&two, B);
        assert!(p.is_on_a_tab(A) && p.is_open(B), "{kind:?}");
        show(&mut p, &home);
        assert!(p.is_open(B) && !p.is_on_a_tab(A), "{kind:?}");
        assert_eq!(p.listed(), [A], "{kind:?}");
        check_invariants(&p.w.state);
    }
}

#[test]
fn the_page_a_pin_was_on_is_listed_when_a_close_shows_the_pin_in_a_window_behind() {
    for kind in KINDS {
        let mut p = App::started(kind);
        let (one, two) = (p.one.clone(), p.two.clone());
        p.go(&one, A);
        let pin = p.copy(&one);
        let child = p.w.open_child(&one, &pin, "https://child.example/", false);
        p.w.state = reloaded(&p.w.state, p.w.now + 1);
        p.go(&two, B);
        assert_eq!(p.w.active(&one), child, "{kind:?}");
        let page = &p.w.state.tabs[&p.copy(&one)];
        assert_eq!((page.url.as_str(), page.page.has_page()), (A, false));
        p.focus(&two);
        let before = p.w.state.clone();
        p.w.close(&[&child]);
        let taken = pages_taken_from_the_front(&before, &p.w.state);
        assert!(taken.is_empty(), "{kind:?}: the page in front stays");
        assert_eq!(p.w.active(&one), p.copy(&one), "{kind:?}");
        assert!(p.is_open(B) && !p.is_on_a_tab(A), "{kind:?}");
        assert_eq!(p.listed(), [A, "https://child.example/"], "{kind:?}");
        check_invariants(&p.w.state);
    }
}

#[test]
fn the_page_a_pin_was_on_is_listed_when_the_pin_is_moved_there_from_another_window() {
    for kind in KINDS {
        for restarted in [false, true] {
            for only_tab in [false, true] {
                for together in [false, true] {
                    let why = format!("{kind:?} {restarted} {only_tab} {together}");
                    let mut p = App::on_two_pages(kind, restarted, A, B);
                    let (window, two) = (p.one.clone(), p.two.clone());
                    let tab = p.copy(&two);
                    if only_tab {
                        let others = p.w.order(&two).into_iter().filter(|t| *t != tab);
                        let tabs = others.collect();
                        p.w.act(Action::ForgetTabs { tabs });
                        assert_eq!(p.w.order(&two), std::slice::from_ref(&tab), "{why}");
                    }
                    p.w.act(match together {
                        true => Action::MoveTabs {
                            tabs: vec![tab],
                            window,
                            before: None,
                        },
                        false => Action::MoveTab {
                            tab,
                            window,
                            index: 0,
                        },
                    });
                    assert!(p.is_open(B) && !p.is_on_a_tab(A), "{why}");
                    assert_eq!(p.listed(), [A], "{why}");
                    check_invariants(&p.w.state);
                }
            }
        }
    }
}

#[test]
fn a_sleeping_pin_put_into_a_split_keeps_its_own_page() {
    for kind in KINDS {
        for restarted in [false, true] {
            for way in KEEPS_ITS_OWN_PAGE {
                let why = format!("{kind:?} {way:?}, restarted: {restarted}");
                let mut p = App::on_two_pages(kind, restarted, A, B);
                p.open(way);
                assert!(p.is_open(B) && p.is_on_a_tab(A), "{why}");
                assert!(p.listed().is_empty(), "{why}");
                check_invariants(&p.w.state);
            }
        }
    }
}

#[test]
fn a_page_that_is_open_or_at_home_or_blank_gets_no_entry() {
    for kind in KINDS {
        for (asleep, why) in [
            (B, "still open"),
            (HOME, "its pinned address"),
            ("about:blank", "a blank page"),
        ] {
            let mut p = App::on_two_pages(kind, false, asleep, B);
            p.open(Way::Click);
            assert!(p.listed().is_empty(), "{kind:?}: {why}");
        }
        let mut p = App::on_two_pages(kind, false, A, B);
        let two = p.two.clone();
        p.w.open_tab(&two, A);
        p.open(Way::Click);
        assert!(p.listed().is_empty(), "{kind:?}: open in another tab");
    }
}

#[test]
fn a_page_at_home_is_listed_if_only_a_blank_page_replaces_it() {
    for kind in KINDS {
        for blank in ["", "about:blank"] {
            let mut p = App::on_two_pages(kind, false, HOME, blank);
            p.open(Way::Click);
            assert!(!p.is_on_a_tab(HOME), "{kind:?} {blank:?}");
            assert_eq!(p.listed(), [HOME], "{kind:?} {blank:?}");
        }
    }
}

#[test]
fn a_page_replaced_again_is_listed_once() {
    for kind in KINDS {
        let mut p = App::on_two_pages(kind, false, A, B);
        let mut copies = Vec::new();
        for _ in 0..3 {
            copies.push(p.copy(&p.one));
            p.open(Way::Click);
            assert_eq!(p.listed(), [A], "{kind:?}");
            p.sleep_in_one(A);
            let two = p.two.clone();
            p.go(&two, B);
        }
        assert_ne!(copies[0], copies[1], "{kind:?}: the copies traded places");
    }
}

#[test]
fn a_shared_top_app_keeps_the_page_it_was_on_in_the_other_profile() {
    let mut w = World::new();
    let home = ProfileId::default_profile();
    let work = ProfileId::new("work");
    let mut profile = Profile::new(work.clone(), "Work", ardia_theme::ProfileColor::Plum, 0);
    profile.share_top_apps = true;
    profile.data_id = Some(home.to_string());
    Arc::make_mut(&mut w.state.profiles).insert(work.clone(), Arc::new(profile));
    Arc::make_mut(&mut w.state.profile_order).push(work.clone());
    let window = w.open();
    w.act(Action::UpdateProfile {
        profile: home.clone(),
        patch: ProfilePatch {
            share_top_apps: Some(true),
            ..ProfilePatch::default()
        },
    });
    let app = w.open_tab(&window, HOME);
    w.set_pin(&app, Some(TabPin::TILE));
    let switch = |w: &mut World, profile: &ProfileId| {
        w.act(Action::SwitchProfile {
            window: window.clone(),
            profile: profile.clone(),
        });
    };
    let copy = |w: &World, profile: &ProfileId| {
        let mut tabs = w.state.tabs.values();
        let mine = |t: &&Arc<_>| is_copy_in(t, &app, profile);
        tabs.find(mine).expect("both profiles have it").id.clone()
    };
    let go = |w: &mut World, profile: &ProfileId, url: &str| {
        let tab = copy(w, profile);
        w.act(Action::ActivateTab { tab });
        let update = PageUpdate {
            url: Some(url.into()),
            ..PageUpdate::default()
        };
        let tab = copy(w, profile);
        w.act(Action::UpdatePage { tab, update });
    };
    go(&mut w, &home, A);
    switch(&mut w, &work);
    let tabs = vec![copy(&w, &home)];
    w.act(Action::SleepTabs { tabs });
    go(&mut w, &work, B);
    assert_eq!(w.state.tabs[&copy(&w, &home)].url, A);
    switch(&mut w, &home);
    assert!(w.state.tabs.values().all(|t| t.url != A));
    let listed: Vec<_> = w.state.closed.tabs.iter().map(|c| &c.tab.url).collect();
    assert_eq!(listed, [A]);
    check_invariants(&w.state);
}

fn is_copy_in(tab: &ardia_state::tabs::Tab, app: &TabId, profile: &ProfileId) -> bool {
    tab.pin_key() == app.as_str() && tab.profile_id == *profile
}
