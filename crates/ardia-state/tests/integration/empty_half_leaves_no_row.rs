use crate::common::{World, check_invariants, reloaded};
use ardia_state::actions::{Action, PageUpdate};
use ardia_state::ids::{TabId, WindowId};
use ardia_state::model::{Orientation, TabPage, TabPin};
use ardia_state::splits::SplitSide;
use ardia_state::tabs::SplitHalf;
use std::sync::Arc;

const HOME: &str = "https://home.example/";
const SECOND: &str = "https://second.example/";
const FRONT: &str = "https://front.example/";
const PICKED: &str = "https://picked.example/";
const TYPED: &str = "https://typed.example/";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Beside {
    FolderTab,
    Row,
    TwoRows,
    TopApp,
    Ordinary,
}

const ALL: [Beside; 5] = [
    Beside::FolderTab,
    Beside::Row,
    Beside::TwoRows,
    Beside::TopApp,
    Beside::Ordinary,
];

const SHARED: [Beside; 2] = [Beside::FolderTab, Beside::TwoRows];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Pick,
    Drop,
}

const WAYS: [Way; 2] = [Way::Pick, Way::Drop];

struct Halves {
    w: World,
    one: WindowId,
    two: WindowId,
    empty: TabId,
    picked: TabId,
    lead: TabId,
    blank_before: Vec<TabId>,
}

impl Halves {
    fn open(beside: Beside) -> Halves {
        let mut w = World::new();
        let one = w.open();
        let first = w.open_tab(&one, HOME);
        w.open_tab(&one, FRONT);
        match beside {
            Beside::FolderTab => drop(w.act(Action::GroupTabs {
                tabs: vec![first.clone()],
                name: "Docs".into(),
                pinned: true,
            })),
            Beside::Row => drop(w.set_pin(&first, Some(TabPin::Row))),
            Beside::TopApp => drop(w.set_pin(&first, Some(TabPin::TILE))),
            Beside::TwoRows => {
                let second = w.open_tab(&one, SECOND);
                for tab in [&first, &second] {
                    w.set_pin(tab, Some(TabPin::Row));
                }
                w.act(Action::SplitTabs {
                    tabs: vec![first.clone(), second],
                    orientation: Orientation::Horizontal,
                });
            }
            Beside::Ordinary => {}
        }
        let two = w.open();
        let picked = w.open_tab(&two, PICKED);
        w.state = reloaded(&w.state, w.now + 1);
        let lead = match beside {
            Beside::Ordinary => w.open_tab(&two, HOME),
            _ => {
                let mut tabs = w.order(&two).into_iter();
                let copy = tabs.find(|t| w.state.tabs[t].pin_key() == first.as_str());
                copy.expect("window two has the pin")
            }
        };
        let window = two.clone();
        w.act(Action::FocusWindow { window });
        w.act(Action::ActivateTab { tab: lead.clone() });
        let blank_before = w.state.tabs.values();
        let blank_before = blank_before.filter(|t| t.url.is_empty());
        let blank_before = blank_before.map(|t| t.id.clone()).collect();
        w.act(Action::OpenSplitPane {
            window: two.clone(),
            side: SplitSide::Right,
            url: None,
        });
        let empty = w.active(&two);
        assert_eq!(w.state.tabs[&empty].url, "", "{beside:?}");
        Halves {
            w,
            one,
            two,
            empty,
            picked,
            lead,
            blank_before,
        }
    }

    fn end(&mut self, way: Way) {
        let (pane, tab) = (self.empty.clone(), self.picked.clone());
        self.w.act(match way {
            Way::Pick => Action::ReplaceSplitPane { pane, tab },
            Way::Drop => Action::PutTabInPane { pane, tab },
        });
        check_invariants(&self.w.state);
    }

    fn blanks(&self) -> [usize; 2] {
        [&self.one, &self.two].map(|window| {
            let tabs = self.w.order(window).into_iter();
            let blank = tabs.filter(|t| self.w.state.tabs[t].url.is_empty());
            blank.filter(|t| !self.blank_before.contains(t)).count()
        })
    }

    fn forget_home(&mut self) {
        let key = self.w.state.tabs[&self.empty].pin_key().to_owned();
        let tabs = Arc::make_mut(&mut self.w.state.tabs);
        for tab in tabs.values_mut().filter(|t| t.pin_key() == key) {
            Arc::make_mut(tab).pinned_url = None;
        }
    }

    fn copy_in_one(&self) -> TabId {
        let key = self.w.state.tabs[&self.empty].pin_key().to_owned();
        let mut tabs = self.w.order(&self.one).into_iter();
        let copy = tabs.find(|t| self.w.state.tabs[t].pin_key() == key);
        copy.expect("window one has the half too")
    }
}

fn arrives(tab: &TabId) -> Action {
    Action::UpdatePage {
        tab: tab.clone(),
        update: PageUpdate {
            url: Some(TYPED.into()),
            loading: Some(false),
            ..PageUpdate::default()
        },
    }
}

#[test]
fn an_empty_half_leaves_no_row_in_any_window() {
    for beside in ALL {
        for way in WAYS {
            let why = format!("{beside:?}, {way:?}");
            let mut p = Halves::open(beside);
            p.end(way);
            assert_eq!(p.blanks(), [0, 0], "{why}");
            assert!(!p.w.state.tabs.contains_key(&p.empty), "{why}");
            assert!(p.w.state.closed.tabs.is_empty(), "{why}");
            let split = p.w.state.split_of(p.lead.as_str());
            let halves = split.map_or(1, |v| v.tab_ids().len());
            let left = if beside == Beside::TwoRows { 2 } else { 1 };
            assert_eq!(halves, left + 1, "{why}");
            assert_eq!(p.w.active(&p.two), p.picked, "{why}");
            let window = Some(p.two.clone());
            let _ = p.w.try_act(Action::ReopenClosed { window });
            assert_eq!(p.blanks(), [0, 0], "{why}, reopened");
            p.w.state = reloaded(&p.w.state, p.w.now + 1);
            assert_eq!(p.blanks(), [0, 0], "{why}, after a restart");
        }
    }
}

#[test]
fn the_empty_half_on_screen_in_both_windows_leaves_no_row_either() {
    for beside in SHARED {
        for filled_in_one in [false, true] {
            for way in WAYS {
                let why = format!("{beside:?}, {way:?}, filled in one: {filled_in_one}");
                let mut p = Halves::open(beside);
                let (tab, window) = (p.copy_in_one(), p.one.clone());
                p.w.act(Action::FocusWindow { window });
                p.w.act(Action::ActivateTab { tab: tab.clone() });
                if filled_in_one {
                    let mut tabs = p.w.order(&p.one).into_iter();
                    let front = tabs.find(|t| p.w.state.tabs[t].url == FRONT);
                    p.picked = front.expect("an ordinary tab in window one");
                    p.empty = tab;
                }
                p.end(way);
                assert_eq!(p.blanks(), [0, 0], "{why}");
            }
        }
    }
}

impl Halves {
    fn drop_beside_lead(&mut self) {
        self.w.act(Action::DropIntoSplit {
            tab: self.empty.clone(),
            anchor: self.lead.clone(),
            side: SplitSide::Right,
        });
    }

    fn keeps_its_row(&self) -> bool {
        self.w.state.in_pinned_container(self.empty.as_str())
    }
}

#[test]
fn an_empty_tab_somebody_put_there_keeps_its_row() {
    for beside in SHARED {
        for put in [
            "a new tab",
            "split again",
            "out and back",
            "copy out and back",
            "named",
        ] {
            for way in WAYS {
                let why = format!("{beside:?}, {put}, {way:?}");
                let mut p = Halves::open(beside);
                let tab = p.empty.clone();
                match put {
                    "a new tab" => {
                        let tab = p.empty.clone();
                        p.w.act(Action::RemoveEmptySplitPane { tab });
                        p.empty = p.w.open_tab(&p.two.clone(), "");
                        match beside {
                            Beside::FolderTab => {
                                let group = p.w.state.group_of(p.lead.as_str());
                                let group = group.expect("Docs").id.clone();
                                let tabs = vec![p.empty.clone()];
                                p.w.act(Action::AddToGroup { group, tabs });
                            }
                            _ => drop(p.w.set_pin(&p.empty.clone(), Some(TabPin::Row))),
                        }
                        p.drop_beside_lead();
                    }
                    "split again" => {
                        let split = p.w.state.split_of(tab.as_str()).expect("a split");
                        let split = split.id.clone();
                        p.w.act(Action::Unsplit { split });
                        p.drop_beside_lead();
                    }
                    "out and back" | "copy out and back" => {
                        let tab = if put == "out and back" {
                            tab
                        } else {
                            p.copy_in_one()
                        };
                        p.w.act(Action::RemoveFromSplit { tab });
                        p.drop_beside_lead();
                    }
                    _ => {
                        let title = Some("Later".into());
                        p.w.act(Action::RenameTab { tab, title });
                    }
                }
                assert!(p.w.state.split_of(p.empty.as_str()).is_some(), "{why}");
                p.end(way);
                assert!(p.keeps_its_row(), "{why}");
            }
        }
    }
}

#[test]
fn a_half_put_in_another_folder_in_one_window_keeps_its_row_in_both() {
    for beside in SHARED {
        for in_one in [false, true] {
            for way in WAYS {
                let why = format!("{beside:?}, moved in window one: {in_one}, {way:?}");
                let mut p = Halves::open(beside);
                let window = if in_one { &p.one } else { &p.two }.clone();
                let tab = p.w.open_tab(&window, "https://other.example/");
                let group = p.w.act(Action::GroupTabs {
                    tabs: vec![tab],
                    name: "Other".into(),
                    pinned: true,
                });
                let group = group.group.expect("another folder");
                let half = if in_one {
                    p.copy_in_one()
                } else {
                    p.empty.clone()
                };
                let tabs = vec![half];
                p.w.act(Action::AddToGroup { group, tabs });
                assert!(p.w.state.split_of(p.empty.as_str()).is_some(), "{why}");
                p.end(way);
                assert!(p.keeps_its_row(), "{why}");
            }
        }
    }
}

#[test]
fn an_empty_half_leaves_no_row_after_its_split_was_turned_around() {
    for beside in SHARED {
        for in_one in [false, true] {
            for flip in [false, true] {
                for way in WAYS {
                    let why = format!("{beside:?}, in window one: {in_one}, {flip}, {way:?}");
                    let mut p = Halves::open(beside);
                    let half = if in_one {
                        p.copy_in_one()
                    } else {
                        p.empty.clone()
                    };
                    let split = p.w.state.split_of(half.as_str()).expect("a split");
                    let split = split.id.clone();
                    p.w.act(match flip {
                        true => Action::FlipSplit { split },
                        false => Action::ReverseSplit { split },
                    });
                    p.end(way);
                    assert_eq!(p.blanks(), [0, 0], "{why}");
                }
            }
        }
    }
}

#[test]
fn a_half_dragged_out_of_a_split_of_three_and_back_keeps_its_row() {
    for in_one in [false, true] {
        for way in WAYS {
            let why = format!("in window one: {in_one}, {way:?}");
            let mut p = Halves::open(Beside::TwoRows);
            let window = if in_one { &p.one } else { &p.two }.clone();
            let aside = p.w.open_tab(&window, "https://aside.example/");
            let half = if in_one {
                p.copy_in_one()
            } else {
                p.empty.clone()
            };
            let key = p.w.state.tabs[&p.lead].pin_key().to_owned();
            let mut tabs = p.w.order(&window).into_iter();
            let lead = tabs.find(|t| p.w.state.tabs[t].pin_key() == key);
            for anchor in [aside, lead.expect("a pinned row")] {
                p.w.act(Action::DropIntoSplit {
                    tab: half.clone(),
                    anchor,
                    side: SplitSide::Right,
                });
            }
            check_invariants(&p.w.state);
            let split = p.w.state.split_of(half.as_str()).expect("a split");
            assert_eq!(split.tab_ids().len(), 3, "{why}: back in the same split");
            (p.empty, p.two) = (half, window.clone());
            if in_one {
                let mut tabs = p.w.order(&window).into_iter();
                let front = tabs.find(|t| p.w.state.tabs[t].url == FRONT);
                p.picked = front.expect("an ordinary tab in window one");
            }
            p.end(way);
            assert!(p.keeps_its_row(), "{why}");
        }
    }
}

#[test]
fn an_empty_half_somebody_pinned_keeps_its_row() {
    for way in WAYS {
        let mut p = Halves::open(Beside::Row);
        p.w.set_pin(&p.empty.clone(), Some(TabPin::Row));
        assert!(p.w.state.split_of(p.empty.as_str()).is_some(), "{way:?}");
        p.end(way);
        assert!(p.keeps_its_row(), "{way:?}");
    }
}

#[test]
fn a_half_with_an_address_is_closed_as_before() {
    for beside in SHARED {
        for arrived in [false, true] {
            for way in WAYS {
                let why = format!("{beside:?}, arrived: {arrived}, {way:?}");
                let mut p = Halves::open(beside);
                p.w.act(Action::Navigate {
                    tab: p.empty.clone(),
                    input: TYPED.into(),
                });
                if arrived {
                    p.w.act(arrives(&p.empty));
                }
                p.end(way);
                assert!(p.keeps_its_row(), "{why}");
                let mut closed = p.w.state.closed.tabs.iter();
                let listed = closed.any(|c| c.tab.url == TYPED);
                let kept = p.w.state.tabs[&p.empty].url == TYPED;
                assert!(kept || listed, "{why}: the address is lost");
            }
        }
    }
}

#[test]
fn a_half_that_went_back_to_a_new_tab_after_a_page_keeps_its_row() {
    for beside in SHARED {
        for way in WAYS {
            let mut p = Halves::open(beside);
            let (half, picked) = (p.empty.clone(), p.picked.clone());
            p.w.act(arrives(&half));
            p.w.act(Action::UpdatePage {
                tab: half.clone(),
                update: PageUpdate {
                    url: Some(String::new()),
                    ..PageUpdate::default()
                },
            });
            p.w.act(Action::ActivateTab { tab: picked });
            let tabs = vec![half.clone()];
            p.w.act(Action::SleepTabs { tabs });
            p.forget_home();
            let now = &p.w.state.tabs[&half];
            assert!(now.url.is_empty() && !now.page.has_page(), "{beside:?}");
            p.end(way);
            assert!(p.keeps_its_row(), "{beside:?}, {way:?}");
        }
    }
}

#[test]
fn a_dropped_tab_leaves_the_split_where_it_was() {
    for with_a_page in [false, true] {
        let mut w = World::new();
        let win = w.open();
        let start = w.active(&win);
        let picked = w.open_tab(&win, PICKED);
        w.open_tab(&win, "https://between.example/");
        let lead = w.open_tab(&win, HOME);
        w.close(&[&start]);
        w.act(Action::ActivateTab { tab: lead });
        w.act(Action::OpenSplitPane {
            window: win.clone(),
            side: SplitSide::Right,
            url: None,
        });
        let pane = w.active(&win);
        if with_a_page {
            w.act(arrives(&pane));
        }
        w.act(Action::PutTabInPane { pane, tab: picked });
        check_invariants(&w.state);
        let mut order = vec!["https://between.example/", HOME, PICKED];
        order.extend(with_a_page.then_some(TYPED));
        assert_eq!(w.urls(&win), order, "with a page: {with_a_page}");
    }
}

#[test]
fn closing_the_empty_half_closes_the_whole_pinned_split_as_before() {
    for beside in SHARED {
        let mut p = Halves::open(beside);
        p.w.act(arrives(&p.lead));
        p.w.act(Action::CloseTabs {
            tabs: vec![p.empty.clone()],
            last_closes_window: true,
        });
        check_invariants(&p.w.state);
        let state = &p.w.state;
        let split = state.split_of(p.lead.as_str()).expect("one row");
        assert!(split.contains(p.empty.as_str()), "{beside:?}");
        for half in split.tab_ids() {
            assert!(!state.tabs[&half].page.has_page(), "{beside:?}");
        }
        assert!(!split.contains(p.w.active(&p.two).as_str()), "{beside:?}");
        let mut closed = state.closed.tabs.iter();
        assert!(closed.any(|c| c.tab.url == TYPED), "{beside:?}");
        assert_eq!(p.blanks(), [1, 1], "{beside:?}");
    }
}

#[test]
fn a_half_is_kept_if_any_copy_has_a_page_even_with_the_mark_still_on() {
    for beside in SHARED {
        for in_one in [false, true] {
            for way in WAYS {
                let why = format!("{beside:?}, page in window one: {in_one}, {way:?}");
                let mut p = Halves::open(beside);
                let half = if in_one {
                    p.copy_in_one()
                } else {
                    p.empty.clone()
                };
                let tabs = Arc::make_mut(&mut p.w.state.tabs);
                let tab = Arc::make_mut(tabs.get_mut(&half).expect("the half"));
                tab.url = TYPED.into();
                tab.page = TabPage::LOADED;
                p.end(way);
                let open = p.w.state.tabs.values().any(|t| t.url == TYPED);
                let mut closed = p.w.state.closed.tabs.iter();
                let listed = closed.any(|c| c.tab.url == TYPED);
                assert!(open || listed, "{why}");
                assert!(p.keeps_its_row(), "{why}");
            }
        }
    }
}

impl Halves {
    fn page_without_address(&mut self, in_one: bool) -> TabId {
        let half = if in_one {
            self.copy_in_one()
        } else {
            self.empty.clone()
        };
        let tabs = Arc::make_mut(&mut self.w.state.tabs);
        let tab = Arc::make_mut(tabs.get_mut(&half).expect("the half"));
        tab.page = TabPage::LOADED;
        assert!(tab.url.is_empty() && tab.pin_home().is_empty());
        half
    }
}

#[test]
fn an_empty_copy_with_an_open_page_is_kept_too() {
    for beside in SHARED {
        for in_one in [false, true] {
            for way in WAYS {
                let mut p = Halves::open(beside);
                let half = p.page_without_address(in_one);
                p.end(way);
                let why = format!("{beside:?}, page in window one: {in_one}, {way:?}");
                assert!(p.keeps_its_row(), "{why}");
                let unloaded = way == Way::Pick && !in_one;
                let open = p.w.state.tabs[&half].page.has_page();
                assert!(open || unloaded, "{why}: the page is gone");
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Left {
    InWindowOne,
    InAWindowOpenedLater,
}

impl Halves {
    fn window_two_closes(&mut self, left: Left) {
        let window = match left {
            Left::InWindowOne => self.one.clone(),
            Left::InAWindowOpenedLater => self.w.open(),
        };
        let key = self.w.state.tabs[&self.empty].pin_key().to_owned();
        for other in [self.two.clone(), self.one.clone()] {
            if other != window {
                self.w.act(Action::CloseWindow { window: other });
            }
        }
        let mut tabs = self.w.order(&window).into_iter();
        let half = tabs.find(|t| self.w.state.tabs[t].pin_key() == key);
        self.empty = half.expect("the half is in the window that is left");
        self.picked = self.w.open_tab(&window, "https://later.example/");
        let tab = self.empty.clone();
        self.w.act(Action::ActivateTab { tab });
        assert!(self.w.state.split_of(self.empty.as_str()).is_some());
        (self.one, self.two) = (window.clone(), window);
    }
}

#[test]
fn an_empty_half_leaves_no_row_after_its_window_closed() {
    let mut wrong = Vec::new();
    for beside in SHARED {
        for left in [Left::InWindowOne, Left::InAWindowOpenedLater] {
            for way in WAYS {
                let mut p = Halves::open(beside);
                p.window_two_closes(left);
                let half = p.empty.clone();
                p.end(way);
                if p.w.state.tabs.contains_key(&half) {
                    wrong.push(format!("{beside:?}, {left:?}, {way:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "the row stayed: {wrong:#?}");
}

#[test]
fn a_half_somebody_kept_keeps_its_row_after_that_window_closed() {
    for beside in SHARED {
        for left in [Left::InWindowOne, Left::InAWindowOpenedLater] {
            for way in WAYS {
                let mut p = Halves::open(beside);
                let tab = p.empty.clone();
                p.w.act(Action::RemoveFromSplit { tab });
                p.drop_beside_lead();
                p.window_two_closes(left);
                p.end(way);
                assert!(p.keeps_its_row(), "{beside:?}, {left:?}, {way:?}");
            }
        }
    }
}

#[test]
fn a_half_with_an_open_page_keeps_its_row_after_that_window_closed() {
    let mut wrong = Vec::new();
    for beside in SHARED {
        for in_one in [false, true] {
            for way in WAYS {
                let mut p = Halves::open(beside);
                p.page_without_address(in_one);
                p.window_two_closes(Left::InAWindowOpenedLater);
                p.end(way);
                if !p.keeps_its_row() {
                    wrong.push(format!("{beside:?}, page in window one: {in_one}, {way:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "the row is gone: {wrong:#?}");
}

#[test]
fn nothing_about_the_empty_half_is_saved() {
    for beside in ALL {
        let p = Halves::open(beside);
        let half = &p.w.state.tabs[&p.empty];
        assert_eq!(half.live.split_half, SplitHalf::Placeholder, "{beside:?}");
        let mut unmarked = p.w.state.clone();
        let tabs = Arc::make_mut(&mut unmarked.tabs);
        let tab = tabs.get_mut(&p.empty).expect("the half");
        Arc::make_mut(tab).live.split_half = SplitHalf::Kept;
        let saved = p.w.state.session_json();
        assert_eq!(saved, unmarked.session_json(), "{beside:?}");
        assert!(!saved.contains("splitHalf"), "{beside:?}");
    }
}

#[test]
fn a_half_with_a_page_in_the_other_window_keeps_its_row() {
    for beside in SHARED {
        for then in ["on its way", "arrived", "with a blank home", "by a page"] {
            for way in WAYS {
                let why = format!("{beside:?}, {then}, {way:?}");
                let mut p = Halves::open(beside);
                let copy = p.copy_in_one();
                if then == "by a page" {
                    p.w.act(arrives(&copy));
                } else {
                    p.w.act(Action::Navigate {
                        tab: copy.clone(),
                        input: TYPED.into(),
                    });
                }
                if ["arrived", "with a blank home"].contains(&then) {
                    p.w.act(arrives(&copy));
                }
                if then == "with a blank home" {
                    p.forget_home();
                }
                p.end(way);
                assert!(p.w.state.in_pinned_container(copy.as_str()), "{why}");
                assert!(p.keeps_its_row(), "{why}");
                let open = p.w.state.tabs.values().any(|t| t.url == TYPED);
                let mut closed = p.w.state.closed.tabs.iter();
                assert!(open || closed.any(|c| c.tab.url == TYPED), "{why}");
            }
        }
    }
}
