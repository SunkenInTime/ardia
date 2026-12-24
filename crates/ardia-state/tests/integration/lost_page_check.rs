use crate::common::{World, lost_for_good, lost_pages};
use ardia_state::actions::{Action, PageUpdate};
use ardia_state::ids::{TabId, WindowId};
use ardia_state::model::TabPin;
use ardia_state::splits::SplitSide;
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
fn a_pins_page_is_not_excused_while_another_window_keeps_the_pins() {
    let (w, one, _, pin, _) = pin_on_two_pages();
    let mut step = Step::take(w, Action::CloseWindow { window: one });
    assert!(step.holds(PAGE));
    assert_eq!(step.explained(), []);
    Arc::make_mut(&mut step.w.state.closed).tabs.clear();
    assert!(!step.holds(PAGE));
    assert_eq!(step.explained(), [(PAGE.to_owned(), None)]);
    assert_eq!(step.unexplained(), [pin]);
}

#[test]
fn one_entry_covers_two_pins_that_were_on_the_same_page() {
    let (mut w, one, ..) = pin_on_two_pages();
    let second = w.open_tab(&one, "https://second.example/");
    w.set_pin(&second, Some(TabPin::Row));
    go_to(&mut w, &second, PAGE);
    let mut step = Step::take(w, Action::CloseWindow { window: one });
    let entries = |step: &Step| {
        let tabs = step.w.state.closed.tabs.iter();
        tabs.filter(|c| c.tab.url == PAGE).count()
    };
    assert_eq!(entries(&step), 1);
    assert_eq!(step.explained(), []);
    Arc::make_mut(&mut step.w.state.closed).tabs.clear();
    assert_eq!(step.unexplained().len(), 2);
}

#[test]
fn a_page_closed_in_one_window_covers_its_picture_in_a_window_that_closes_too() {
    let (mut w, one, two, left, page) = pin_on(HOME);
    go_to(&mut w, &page, PAGE);
    for _ in 0..2 {
        w.act(Action::ActivateTab { tab: left.clone() });
    }
    let (picture, shown) = (&w.state.tabs[&left], &w.state.tabs[&page]);
    assert_eq!((&picture.window_id, picture.url.as_str()), (&one, PAGE));
    assert!(!picture.page.has_page());
    assert_eq!(shown.window_id, two);
    assert!(shown.page.has_page());
    let mut tabs = vec![page.clone()];
    let rest = w.order(&one).into_iter();
    tabs.extend(rest.filter(|t| !w.state.in_pinned_container(t.as_str())));
    let close = Action::CloseTabs {
        tabs,
        last_closes_window: true,
    };
    let mut step = Step::take(w, close);
    assert!(!step.w.state.windows.contains_key(&one));
    assert!(step.holds(PAGE));
    assert_eq!(step.explained(), []);
    Arc::make_mut(&mut step.w.state.closed).tabs.clear();
    assert_eq!(step.unexplained(), [left, page]);
}

#[test]
fn an_exception_names_a_fault_that_still_happens() {
    let known = |issue| vec![(PAGE.to_owned(), Some(issue))];
    let fixed = "this fault is fixed: remove its exception from known_fault";

    let mut w = World::new();
    let only = w.open();
    let pin = w.open_tab(&only, HOME);
    w.set_pin(&pin, Some(TabPin::Row));
    go_to(&mut w, &pin, PAGE);
    let step = Step::take(w, Action::CloseWindow { window: only });
    assert!(!step.holds(PAGE));
    assert_eq!(step.explained(), known("#15663"), "{fixed}");
    assert!(step.unexplained().is_empty());

    let step = only_tab_moved_onto_its_sleeping_copy();
    assert!(!step.holds(PAGE));
    assert_eq!(step.explained(), known("#15358"), "{fixed}");
    assert!(step.unexplained().is_empty());
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Row,
    TopApp,
    FolderTab,
}

const KINDS: [Kind; 3] = [Kind::Row, Kind::TopApp, Kind::FolderTab];

struct Pins {
    w: World,
    windows: [WindowId; 2],
    key: TabId,
}

impl Pins {
    fn new(kind: Kind) -> Pins {
        let mut w = World::new();
        let one = w.open();
        let key = w.open_tab(&one, HOME);
        match kind {
            Kind::Row => drop(w.set_pin(&key, Some(TabPin::Row))),
            Kind::TopApp => drop(w.set_pin(&key, Some(TabPin::TILE))),
            Kind::FolderTab => drop(w.act(Action::GroupTabs {
                tabs: vec![key.clone()],
                name: "Docs".into(),
                pinned: true,
            })),
        }
        w.open_tab(&one, FRONT);
        let two = w.open();
        w.open_tab(&two, FRONT);
        let windows = [one, two];
        Pins { w, windows, key }
    }

    fn copy(&self, at: usize) -> TabId {
        let copies = self.w.order(&self.windows[at]).into_iter();
        let mut copies = copies.filter(|t| self.w.state.tabs[t].pin_key() == self.key.as_str());
        copies.next().expect("every window has the pin")
    }

    fn visit(&mut self, at: usize, url: &str) {
        let tab = self.copy(at);
        self.w.act(Action::ActivateTab { tab });
        let tab = self.copy(at);
        go_to(&mut self.w, &tab, url);
    }

    fn sleep(&mut self, at: usize) {
        self.w.open_tab(&self.windows[at].clone(), FRONT);
        let tabs = vec![self.copy(at)];
        self.w.act(Action::SleepTabs { tabs });
    }

    fn asleep_on_two_pages(kind: Kind) -> Pins {
        let mut p = Pins::new(kind);
        for (at, url) in [(0, PAGE), (1, OTHER)] {
            p.visit(at, url);
            p.sleep(at);
        }
        p
    }
}

fn is_known(step: &Step, page: &str, issue: &'static str, why: &str) {
    let known = [(page.to_owned(), Some(issue))];
    assert!(
        !step.holds(page),
        "{why}: {issue} is fixed, remove its exception"
    );
    assert_eq!(step.explained(), known, "{why}");
    assert!(step.unexplained().is_empty(), "{why}");
}

#[test]
fn a_sleeping_pin_still_loses_its_page_in_these_known_ways() {
    for kind in KINDS {
        let why = format!("{kind:?}");
        let mut p = Pins::asleep_on_two_pages(kind);
        p.visit(1, OTHER);
        let click = Action::ActivateTab { tab: p.copy(0) };
        is_known(&Step::take(p.w, click), PAGE, "#15372", &why);

        let mut p = Pins::asleep_on_two_pages(kind);
        p.visit(1, OTHER);
        let close = Action::CloseTabs {
            tabs: vec![p.copy(0)],
            last_closes_window: false,
        };
        is_known(&Step::take(p.w, close), PAGE, "#16026", &why);

        let mut p = Pins::asleep_on_two_pages(kind);
        p.visit(1, OTHER);
        let tab = p.w.open_tab(&p.windows[1].clone(), "https://new.example/");
        let pin = Some(TabPin::Row);
        let another = Step::take(p.w, Action::SetPin { tab, pin });
        if kind == Kind::FolderTab {
            assert!(another.holds(PAGE), "{why}");
            assert_eq!(another.explained(), [], "{why}");
        } else {
            is_known(&another, PAGE, "#15373", &why);
        }

        let mut p = Pins::asleep_on_two_pages(kind);
        p.visit(1, OTHER);
        let (tab, url) = (p.copy(1), Some("https://moved.example/".into()));
        let address = Step::take(p.w, Action::SetPinnedUrl { tab, url });
        is_known(&address, PAGE, "#15373", &why);
    }
}

#[test]
fn a_sleeping_pin_closed_with_its_window_still_loses_its_page() {
    for (page, other) in [(PAGE, OTHER), (HOME, "")] {
        let (mut w, one, two, pin, copy) = pin_on(page);
        go_to(&mut w, &copy, other);
        w.open_tab(&two, FRONT);
        assert_eq!(w.state.tabs[&pin].url, page);
        let close = Action::CloseTabs {
            tabs: w.order(&one),
            last_closes_window: true,
        };
        let step = Step::take(w, close);
        assert!(!step.w.state.windows.contains_key(&one));
        is_known(&step, page, "#16026", page);
    }
}

#[test]
fn a_shared_tab_in_a_split_still_loses_its_page_with_its_window() {
    for in_folder in [false, true] {
        let mut w = World::new();
        let one = w.open();
        let half = w.open_tab(&one, PAGE);
        let beside = w.open_tab(&one, FRONT);
        w.act(Action::DropIntoSplit {
            tab: beside,
            anchor: half.clone(),
            side: SplitSide::Right,
        });
        let two = w.open();
        let copy = w.open_tab(&two, OTHER);
        if in_folder {
            w.act(Action::GroupTabs {
                tabs: vec![copy.clone()],
                name: "Docs".into(),
                pinned: true,
            });
        }
        w.set_setting("shareTabsAcrossWindows", true);
        let key = w.state.tabs[&copy].pin_key().to_owned();
        let tabs = Arc::make_mut(&mut w.state.tabs);
        Arc::make_mut(tabs.get_mut(&half).unwrap()).pin_key = Some(key);
        assert!(w.state.split_of(half.as_str()).is_some());
        let step = Step::take(w, Action::CloseWindow { window: one });
        is_known(&step, PAGE, "#16043", &format!("in a folder: {in_folder}"));
    }
}

#[test]
fn a_folder_moved_out_of_the_pins_where_its_tab_is_blank_still_loses_the_page() {
    let mut w = World::new();
    w.set_setting("shareTabsAcrossWindows", true);
    let one = w.open();
    w.open_tab(&one, FRONT);
    let new = Action::NewTab {
        window: one.clone(),
        tab: ardia_state::actions::NewTab {
            background: true,
            ..Default::default()
        },
    };
    let tab = w.act(new).tab.unwrap();
    w.act(Action::GroupTabs {
        tabs: vec![tab.clone()],
        name: "Docs".into(),
        pinned: true,
    });
    let two = w.open();
    w.open_tab(&two, OTHER);
    go_to(&mut w, &tab, PAGE);
    let url = Some(PAGE.into());
    w.act(Action::SetPinnedUrl {
        tab: tab.clone(),
        url,
    });
    w.open_tab(&one, "https://last.example/");
    w.act(Action::SleepTabs { tabs: vec![tab] });
    let mut groups = w.state.groups.values();
    let group = groups.find(|g| g.window_id == two).unwrap().id.clone();
    let step = Step::take(
        w,
        Action::MoveGroup {
            group,
            before: None,
            pinned: false,
            parent: None,
        },
    );
    is_known(&step, PAGE, "#16043", "moved out in window two");
}

fn split_in_window_two(p: &mut Pins, url: &str) -> (TabId, Action) {
    let window = p.windows[1].clone();
    let beside = p.w.open_tab(&window, "https://beside.example/");
    p.w.act(Action::DropIntoSplit {
        tab: beside,
        anchor: p.copy(1),
        side: SplitSide::Right,
    });
    let half = p.copy(1);
    go_to(&mut p.w, &half, url);
    let split = p.w.state.split_of(half.as_str()).unwrap().id.clone();
    (half, Action::Unsplit { split })
}

fn split_about_to_end(p: &mut Pins) -> Action {
    let (_, ends) = split_in_window_two(p, OTHER);
    p.visit(0, PAGE);
    ends
}

#[test]
fn a_pins_home_is_still_lost_when_a_split_ends_and_its_blank_page_stays() {
    for kind in [Kind::Row, Kind::TopApp] {
        for url in ["", OTHER] {
            let why = format!("{kind:?}, the split is on {url:?}");
            let mut p = Pins::new(kind);
            p.visit(0, HOME);
            let home = p.copy(0);
            let (half, ends) = split_in_window_two(&mut p, url);
            let tabs = &p.w.state.tabs;
            assert!(tabs[&home].page.has_page() && tabs[&half].page.has_page());
            assert_eq!((&*tabs[&home].url, &*tabs[&half].url), (HOME, url), "{why}");
            let step = Step::take(p.w, ends);
            assert_eq!(step.w.state.tabs[&home].url, url, "{why}");
            if url.is_empty() {
                is_known(&step, HOME, "#16190", &why);
            } else {
                assert_eq!(step.explained(), [], "{why}");
            }
        }
    }
}

#[test]
fn a_page_replaced_when_a_split_ends_is_lost_if_its_entry_is_missing() {
    for kind in [Kind::Row, Kind::TopApp] {
        let mut p = Pins::new(kind);
        let ends = split_about_to_end(&mut p);
        let mut step = Step::take(p.w, ends);
        assert!(step.holds(OTHER), "{kind:?}");
        assert_eq!(step.explained(), [], "{kind:?}");
        Arc::make_mut(&mut step.w.state.closed).tabs.clear();
        assert_eq!(step.explained(), [(OTHER.to_owned(), None)], "{kind:?}");
    }
}

#[test]
fn an_older_entry_of_the_pins_other_copy_covers_the_page() {
    for kind in [Kind::Row, Kind::TopApp] {
        let mut p = Pins::new(kind);
        let ends = split_about_to_end(&mut p);
        p.w.act(ends);
        p.visit(1, OTHER);
        let ends = split_about_to_end(&mut p);
        let step = Step::take(p.w, ends);
        let entries = &step.w.state.closed.tabs;
        assert_eq!(entries.len(), 1, "{kind:?}");
        assert!(entries[0].closed_at < step.w.now, "{kind:?}");
        assert_eq!(step.explained(), [], "{kind:?}");
    }
}

#[test]
fn a_sleeping_pin_at_home_follows_its_new_address_and_loses_nothing() {
    for kind in KINDS {
        let mut p = Pins::new(kind);
        p.visit(0, HOME);
        p.sleep(0);
        p.visit(1, OTHER);
        let sleeping = p.copy(0);
        assert_eq!(p.w.state.tabs[&sleeping].url, HOME, "{kind:?}");
        let (tab, url) = (p.copy(1), Some("https://moved.example/".into()));
        let step = Step::take(p.w, Action::SetPinnedUrl { tab, url });
        let now = &step.w.state.tabs[&sleeping];
        assert_eq!(now.url, "https://moved.example/", "{kind:?}");
        assert!(!step.holds(HOME), "{kind:?}");
        assert_eq!(step.explained(), [], "{kind:?}");
    }
}

#[test]
fn a_page_whose_tab_stays_is_lost_if_its_entry_is_missing() {
    for kind in KINDS {
        let mut p = Pins::new(kind);
        p.visit(0, PAGE);
        p.sleep(0);
        let tab = p.copy(0);
        let close = Action::CloseTabs {
            tabs: vec![tab.clone()],
            last_closes_window: false,
        };
        let mut step = Step::take(p.w, close);
        assert!(step.w.state.tabs.contains_key(&tab), "{kind:?}");
        assert_eq!(step.explained(), [], "{kind:?}");
        Arc::make_mut(&mut step.w.state.closed).tabs.clear();
        assert_eq!(step.explained().len(), 1, "{kind:?}");
        assert_eq!(step.explained()[0].0, PAGE, "{kind:?}");
    }
}

#[test]
fn a_page_that_goes_on_or_is_followed_is_not_lost() {
    for kind in KINDS {
        let mut p = Pins::new(kind);
        p.visit(0, PAGE);
        p.visit(1, PAGE);
        let goes_on = |tab: TabId| Action::UpdatePage {
            tab,
            update: PageUpdate {
                url: Some(OTHER.into()),
                ..PageUpdate::default()
            },
        };
        let picture = p.copy(0);
        let step = goes_on(p.copy(1));
        let step = Step::take(p.w, step);
        assert_eq!(step.w.state.tabs[&picture].url, OTHER, "{kind:?}");
        assert!(!step.holds(PAGE), "{kind:?}");
        assert_eq!(step.explained(), [], "{kind:?}");

        let mut p = Pins::new(kind);
        p.visit(0, HOME);
        p.sleep(0);
        let (tab, url) = (p.copy(0), Some(OTHER.into()));
        let step = Step::take(p.w, Action::SetPinnedUrl { tab, url });
        assert_eq!(step.explained(), [], "{kind:?}");
    }
}
