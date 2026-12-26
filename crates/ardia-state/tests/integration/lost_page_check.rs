use crate::common::{World, lost_for_good, lost_pages, reloaded};
use ardia_state::actions::{Action, PageUpdate};
use ardia_state::ids::{TabId, WindowId};
use ardia_state::model::{Orientation, PageKind, TabPin};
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
fn a_pins_home_is_lost_without_its_entry_if_its_window_closes_and_only_blank_copies_stay() {
    for blank in ["", "about:blank"] {
        let (mut w, one, _, pin, copy) = pin_on(HOME);
        go_to(&mut w, &copy, blank);
        let mut step = Step::take(w, Action::CloseWindow { window: one });
        assert_eq!(step.w.state.tabs[&copy].url, blank);
        assert!(step.holds(HOME), "{blank:?}");
        assert_eq!(step.explained(), [], "{blank:?}");
        Arc::make_mut(&mut step.w.state.closed).tabs.clear();
        assert_eq!(step.unexplained(), [pin], "{blank:?}");
    }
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
}

#[test]
fn a_page_replaced_by_moving_its_pin_there_is_lost_without_its_entry() {
    let mut step = only_tab_moved_onto_its_sleeping_copy();
    assert!(step.holds(PAGE));
    assert_eq!(step.explained(), []);
    Arc::make_mut(&mut step.w.state.closed).tabs.clear();
    assert_eq!(step.unexplained().len(), 1);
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
        let window = self.windows[at].clone();
        self.w.act(Action::FocusWindow { window });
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

fn close(tabs: Vec<TabId>) -> Action {
    Action::CloseTabs {
        tabs,
        last_closes_window: false,
    }
}

fn listed(s: &BrowserState) -> Vec<&str> {
    s.closed.snapshots().map(|t| t.url.as_str()).collect()
}

#[test]
fn closing_a_sleeping_pin_lists_its_page_while_another_page_is_open_elsewhere() {
    for kind in KINDS {
        for keeps_page in [false, true] {
            for on_screen in [true, false] {
                let why = format!("{kind:?}, keeps page: {keeps_page}, on screen: {on_screen}");
                let mut p = Pins::asleep_on_two_pages(kind);
                p.w.set_setting("pinnedTabsReopenAtPinnedUrl", !keeps_page);
                p.visit(1, OTHER);
                let (sleeping, holder) = (p.copy(0), p.copy(1));
                if !on_screen {
                    p.w.open_tab(&p.windows[1].clone(), FRONT);
                }
                assert!(p.w.state.tabs[&holder].page.has_page(), "{why}");
                let window = p.windows[0].clone();
                let mut step = Step::take(p.w, close(vec![sleeping.clone()]));
                assert_eq!(step.explained(), [], "{why}");
                let stays = step.w.state.tabs[&sleeping].url == PAGE;
                assert_eq!(stays, keeps_page && on_screen, "{why}");
                let times = listed(&step.w.state).iter().filter(|u| **u == PAGE).count();
                assert_eq!(times, usize::from(!stays), "{why}");
                if stays {
                    continue;
                }
                let open = |s: &BrowserState| s.tabs[&holder].page.has_page();
                assert_eq!(open(&step.w.state), on_screen, "{why}");
                let newest = if on_screen { PAGE } else { OTHER };
                assert_eq!(listed(&step.w.state).last(), Some(&newest), "{why}");
                for _ in 0..if on_screen { 1 } else { 2 } {
                    let window = Some(window.clone());
                    step.w.act(Action::ReopenClosed { window });
                }
                let shown = step.w.active_url(&window);
                assert_eq!(shown, PAGE, "{why}: the entry shows the page");
                assert_eq!(open(&step.w.state), on_screen, "{why}: the other page");
            }
        }
    }
}

#[test]
fn closing_a_sleeping_pin_lists_nothing_while_the_same_page_is_open_elsewhere() {
    for kind in KINDS {
        for on_screen in [true, false] {
            let why = format!("{kind:?}, on screen: {on_screen}");
            let mut p = Pins::asleep_on_two_pages(kind);
            p.visit(1, PAGE);
            let (sleeping, holder) = (p.copy(0), p.copy(1));
            if !on_screen {
                p.w.open_tab(&p.windows[1].clone(), FRONT);
            }
            assert_eq!(p.w.state.tabs[&sleeping].url, PAGE, "{why}");
            assert!(p.w.state.tabs[&sleeping].page.is_asleep(), "{why}");
            let step = Step::take(p.w, close(vec![sleeping]));
            let closed_too = !step.w.state.tabs[&holder].page.has_page();
            assert_eq!(closed_too, !on_screen, "{why}");
            let once = [PAGE].repeat(usize::from(closed_too));
            assert_eq!(listed(&step.w.state), once, "{why}");
            assert_eq!(step.explained(), [], "{why}");
        }
    }
}

impl Pins {
    fn with_an_older_entry(kind: Kind) -> Pins {
        let mut p = Pins::new(kind);
        p.visit(0, PAGE);
        p.w.act(close(vec![p.copy(0)]));
        assert_eq!(listed(&p.w.state), [PAGE], "{kind:?}");
        p.visit(0, PAGE);
        p.sleep(0);
        p
    }
}

fn comes_back(w: &mut World, page: &str) -> bool {
    let shows_it = |w: &World| {
        let mut tabs = w.state.tabs.values();
        tabs.any(|t| t.url == page && !matches!(t.page.kind, PageKind::Frozen { .. }))
    };
    while !shows_it(w) && !w.state.closed.tabs.is_empty() {
        w.act(Action::ReopenClosed { window: None });
    }
    shows_it(w)
}

type Leaves = fn(&mut Pins) -> Action;

#[test]
fn a_page_its_pin_already_has_in_the_list_still_comes_back_however_it_is_left() {
    let ways: [(&str, bool, Leaves); 7] = [
        ("closed", true, |p| close(vec![p.copy(0)])),
        ("opened", true, |p| Action::ActivateTab { tab: p.copy(0) }),
        ("opened beside", true, |p| Action::SplitBeside {
            tab: p.copy(0),
            side: SplitSide::Left,
        }),
        ("closed elsewhere", false, |p| close(vec![p.copy(1)])),
        ("new pinned address", true, |p| Action::SetPinnedUrl {
            tab: p.copy(1),
            url: Some("https://moved.example/".into()),
        }),
        ("window closed", true, |p| Action::CloseWindow {
            window: p.windows[0].clone(),
        }),
        ("closed with its window", true, |p| Action::CloseTabs {
            tabs: p.w.order(&p.windows[0]),
            last_closes_window: true,
        }),
    ];
    for kind in KINDS {
        for ((way, back_to_home, leave), opened_again) in
            ways.iter().flat_map(|way| [(way, false), (way, true)])
        {
            let why = format!("{kind:?}, {way}, the pin is opened again: {opened_again}");
            let mut p = Pins::with_an_older_entry(kind);
            p.w.set_setting("pinnedTabsReopenAtPinnedUrl", *back_to_home);
            p.visit(1, OTHER);
            assert_eq!(p.w.state.tabs[&p.copy(0)].url, PAGE, "{why}");
            let action = leave(&mut p);
            let mut step = Step::take(p.w, action);
            assert_eq!(step.explained(), [], "{why}");
            let pages = listed(&step.w.state);
            let times = pages.iter().filter(|u| **u == PAGE).count();
            assert!((1..=2).contains(&times), "{why}: {pages:?}");
            let one = step.w.state.windows.values().next().unwrap().id.clone();
            if opened_again {
                let order = step.w.order(&one);
                let mut pins = order.into_iter();
                let pin = pins.find(|t| step.w.state.in_pinned_container(t.as_str()));
                go_to(&mut step.w, &pin.expect("a pin"), "https://later.example/");
            }
            assert!(comes_back(&mut step.w, PAGE), "{why}");
        }
    }
}

#[test]
fn a_page_listed_as_a_regular_tab_is_not_listed_again_by_the_next_close() {
    for kind in KINDS {
        let why = format!("{kind:?}");
        let mut p = Pins::with_an_older_entry(kind);
        let mut counts = Vec::new();
        for _ in 0..3 {
            p.visit(1, OTHER);
            assert_eq!(p.w.state.tabs[&p.copy(0)].url, PAGE, "{why}");
            p.w.act(close(vec![p.copy(0)]));
            let pages = listed(&p.w.state);
            counts.push(pages.iter().filter(|u| **u == PAGE).count());
            p.sleep(1);
            p.visit(0, PAGE);
            p.sleep(0);
        }
        let expected = 1 + usize::from(kind != Kind::FolderTab);
        assert_eq!(counts, [expected; 3], "{why}");
    }
}

#[test]
fn closing_several_sleeping_pins_at_once_lists_each_page_once() {
    for both_windows in [false, true] {
        for one_on_screen in [false, true] {
            let why = format!("both windows: {both_windows}, one on screen: {one_on_screen}");
            let mut w = World::new();
            let one = w.open();
            let pins: Vec<TabId> = (0..3)
                .map(|n| w.open_tab(&one, &format!("https://home-{n}.example/")))
                .collect();
            w.set_pin(&pins[0], Some(TabPin::Row));
            w.set_pin(&pins[1], Some(TabPin::TILE));
            w.act(Action::GroupTabs {
                tabs: vec![pins[2].clone()],
                name: "Docs".into(),
                pinned: true,
            });
            w.open_tab(&one, FRONT);
            let two = w.open();
            w.open_tab(&two, FRONT);
            let copies = |w: &World, window: &WindowId| -> Vec<TabId> {
                let order = w.order(window);
                let of = |pin: &TabId| {
                    let mut tabs = order.iter();
                    let copy = tabs.find(|t| w.state.tabs[*t].pin_key() == pin.as_str());
                    copy.expect("every window has the pin").clone()
                };
                pins.iter().map(of).collect()
            };
            let mut pages = Vec::new();
            for (window, name) in [(&one, "left"), (&two, "open")] {
                w.act(Action::FocusWindow {
                    window: window.clone(),
                });
                for n in 0..3 {
                    let url = format!("https://{name}-{n}.example/");
                    let tab = copies(&w, window)[n].clone();
                    w.act(Action::ActivateTab { tab });
                    let tab = copies(&w, window)[n].clone();
                    go_to(&mut w, &tab, &url);
                    pages.push(url);
                }
                w.open_tab(window, FRONT);
                if window == &one {
                    let tabs = copies(&w, window);
                    w.act(Action::SleepTabs { tabs });
                }
            }
            if one_on_screen {
                let tab = copies(&w, &two)[0].clone();
                w.act(Action::ActivateTab { tab });
            }
            let mut tabs = copies(&w, &one);
            for (n, tab) in tabs.iter().enumerate() {
                assert_eq!(w.state.tabs[tab].url, pages[n], "{why}");
            }
            if both_windows {
                tabs.extend(copies(&w, &two));
            }
            let step = Step::take(w, close(tabs));
            assert_eq!(step.explained(), [], "{why}");
            for page in &pages {
                let times = listed(&step.w.state).iter().filter(|u| *u == page).count();
                let open = step.w.state.tabs.values().any(|t| t.url == *page);
                assert_eq!(times, usize::from(!open), "{why}, {page}");
            }
        }
    }
}

#[test]
fn replacing_a_split_pane_lists_the_page_of_a_top_app_asleep_in_it() {
    let mut p = Pins::new(Kind::TopApp);
    p.visit(0, PAGE);
    let one = p.windows[0].clone();
    let beside = p.w.open_tab(&one, "https://beside.example/");
    let tab = p.w.open_tab(&one, "https://taker.example/");
    p.w.act(Action::SplitTabs {
        tabs: vec![p.copy(0), beside.clone()],
        orientation: Orientation::Horizontal,
    });
    let split = p.w.state.split_of(beside.as_str()).expect("a split");
    let mut panes = split.tab_ids().into_iter();
    let pane = panes.find(|t| p.w.state.tabs[t].url == PAGE);
    let pane = pane.expect("the Top App is in the split");
    p.w.act(Action::ActivateTab { tab: tab.clone() });
    p.w.act(Action::SleepTabs {
        tabs: vec![pane.clone()],
    });
    p.visit(1, OTHER);
    assert_eq!(p.w.state.tabs[&pane].url, PAGE);
    let step = Step::take(p.w, Action::ReplaceSplitPane { pane, tab });
    assert_eq!(listed(&step.w.state), [PAGE]);
    assert_eq!(step.explained(), []);
}

#[test]
fn closing_a_pin_that_keeps_its_page_lists_the_page_its_sleeping_copy_leaves() {
    for kind in KINDS {
        let why = format!("{kind:?}");
        let mut p = Pins::asleep_on_two_pages(kind);
        p.w.set_setting("pinnedTabsReopenAtPinnedUrl", false);
        p.visit(1, OTHER);
        let sleeping = p.copy(0);
        let close = Action::CloseTabs {
            tabs: vec![p.copy(1)],
            last_closes_window: false,
        };
        let mut step = Step::take(p.w, close);
        assert_eq!(step.w.state.tabs[&sleeping].url, OTHER, "{why}: it follows");
        let listed: Vec<_> = step.w.state.closed.tabs.iter().collect();
        let pages: Vec<_> = listed.iter().map(|c| c.tab.url.as_str()).collect();
        assert_eq!(pages, [PAGE, OTHER], "{why}: the closed page is the newest");
        assert!(listed[0].tab.pin.is_none(), "{why}: as a regular tab");
        assert_eq!(step.explained(), [], "{why}");
        Arc::make_mut(&mut step.w.state.closed).tabs.clear();
        assert_eq!(step.unexplained(), [sleeping], "{why}");
    }
}

#[test]
fn closing_a_pin_that_keeps_its_page_lists_the_pages_of_all_its_sleeping_copies() {
    const THIRD: &str = "https://third.example/";
    for kind in KINDS {
        for (third, left) in [(THIRD, vec![PAGE, THIRD]), (PAGE, vec![PAGE])] {
            let why = format!("{kind:?}, the third window's copy sleeps on {third}");
            let mut p = Pins::new(kind);
            p.w.set_setting("pinnedTabsReopenAtPinnedUrl", false);
            let closing = p.windows[1].clone();
            for (window, url) in [(p.windows[0].clone(), PAGE), (p.w.open(), third)] {
                p.w.open_tab(&window, FRONT);
                p.windows[1] = window;
                p.visit(1, url);
                p.sleep(1);
            }
            p.windows[1] = closing;
            p.visit(1, OTHER);
            let close = Action::CloseTabs {
                tabs: vec![p.copy(1)],
                last_closes_window: false,
            };
            let step = Step::take(p.w, close);
            let listed = step.w.state.closed.tabs.iter();
            let mut pages: Vec<_> = listed.map(|c| c.tab.url.as_str()).collect();
            assert_eq!(
                pages.pop(),
                Some(OTHER),
                "{why}: the closed page is the newest"
            );
            pages.sort_unstable();
            assert_eq!(pages, left, "{why}");
            assert_eq!(step.explained(), [], "{why}");
        }
    }
}

#[test]
fn closing_a_pin_that_keeps_its_page_lists_nothing_else_if_no_page_is_left() {
    for kind in KINDS {
        for sleeps_on in [HOME, OTHER, "about:blank"] {
            let why = format!("{kind:?}, the copy sleeps on {sleeps_on}");
            let mut p = Pins::new(kind);
            p.w.set_setting("pinnedTabsReopenAtPinnedUrl", false);
            p.visit(0, sleeps_on);
            p.sleep(0);
            p.visit(1, OTHER);
            let close = Action::CloseTabs {
                tabs: vec![p.copy(1)],
                last_closes_window: false,
            };
            let step = Step::take(p.w, close);
            let listed = step.w.state.closed.tabs.iter();
            let pages: Vec<_> = listed.map(|c| c.tab.url.as_str()).collect();
            assert_eq!(pages, [OTHER], "{why}");
            assert_eq!(step.explained(), [], "{why}");
        }
    }
}

#[test]
fn reopening_a_closed_pin_still_loses_an_address() {
    for kind in [Kind::Row, Kind::TopApp] {
        let why = format!("{kind:?}: this check misses {PAGE}, but the app loses {OTHER}");
        let mut p = Pins::new(kind);
        p.visit(0, OTHER);
        let close = Action::CloseTabs {
            tabs: vec![p.copy(0)],
            last_closes_window: false,
        };
        p.w.act(close);
        p.visit(0, PAGE);
        p.sleep(0);
        let step = Step::take(p.w, Action::ReopenClosed { window: None });
        is_known(&step, PAGE, "#15912", &why);
    }
}

#[test]
fn a_sleeping_pin_stays_on_its_page_when_other_pins_change() {
    for kind in KINDS {
        for change in ["rename", "pin", "unpin", "move", "close a folder"] {
            let why = format!("{kind:?}, {change}");
            let mut p = Pins::new(kind);
            let two = p.windows[1].clone();
            let [first, second, foldered] = ["first", "second", "foldered"]
                .map(|name| p.w.open_tab(&two, &format!("https://{name}.example/")));
            for tab in [&first, &second] {
                p.w.set_pin(tab, Some(TabPin::Row));
            }
            p.w.act(Action::GroupTabs {
                tabs: vec![foldered.clone()],
                name: "Papers".into(),
                pinned: true,
            });
            let plain = p.w.open_tab(&two, "https://plain.example/");
            p.visit(0, PAGE);
            p.sleep(0);
            p.visit(1, OTHER);
            p.sleep(1);
            let sleeping = p.copy(0);
            assert_eq!(p.w.state.tabs[&sleeping].url, PAGE, "{why}");
            let action = match change {
                "rename" => Action::RenameTab {
                    tab: first,
                    title: Some("Renamed".into()),
                },
                "pin" => Action::SetPin {
                    tab: plain,
                    pin: Some(TabPin::Row),
                },
                "unpin" => Action::SetPin {
                    tab: first,
                    pin: None,
                },
                "move" => Action::MoveTab {
                    tab: second,
                    window: two,
                    index: 0,
                },
                _ => Action::DeleteGroup {
                    group: p.w.state.group_of(foldered.as_str()).unwrap().id.clone(),
                },
            };
            let step = Step::take(p.w, action);
            let there = |s: &BrowserState| {
                let window = &s.windows[&p.windows[0]];
                let tabs = window.tab_ids.iter().map(|t| Arc::clone(&s.tabs[t]));
                let groups = s.groups.values().filter(|g| g.window_id == window.id);
                (
                    tabs.collect::<Vec<_>>(),
                    groups.cloned().collect::<Vec<_>>(),
                )
            };
            let (before, after) = (there(&step.before), there(&step.w.state));
            assert!(before != after, "{why}: reached the other window");
            assert_eq!(step.w.state.tabs[&sleeping].url, PAGE, "{why}");
            assert_eq!(step.explained(), [], "{why}");
        }
    }
}

#[test]
fn a_sleeping_pin_goes_to_its_new_pinned_address_and_its_page_is_listed() {
    let moved = "https://moved.example/";
    for kind in KINDS {
        let why = format!("{kind:?}");
        let mut p = Pins::asleep_on_two_pages(kind);
        p.visit(1, OTHER);
        let (sleeping, tab, url) = (p.copy(0), p.copy(1), Some(moved.into()));
        let mut step = Step::take(p.w, Action::SetPinnedUrl { tab, url });
        assert_eq!(step.w.state.tabs[&sleeping].url, moved, "{why}");
        let listed = step.w.state.closed.tabs.iter();
        let listed: Vec<_> = listed.filter(|c| c.tab.url == PAGE).collect();
        assert_eq!(listed.len(), 1, "{why}");
        assert!(listed[0].tab.pin.is_none(), "{why}: as a regular tab");
        assert_eq!(step.explained(), [], "{why}");
        Arc::make_mut(&mut step.w.state.closed).tabs.clear();
        assert_eq!(step.unexplained(), [sleeping], "{why}");
    }
}

#[test]
fn a_sleeping_copy_stays_on_its_page_when_a_split_gets_another_pinned_row() {
    let mut p = Pins::new(Kind::Row);
    let pane = p.w.open_tab(&p.windows[1].clone(), "https://pane.example/");
    p.w.set_pin(&pane, Some(TabPin::Row));
    let tabs = vec![p.copy(1), pane];
    p.w.act(Action::SplitTabs {
        tabs,
        orientation: Orientation::Horizontal,
    });
    p.visit(0, PAGE);
    p.sleep(0);
    p.visit(1, OTHER);
    let sleeping = p.copy(0);
    let (tab, side) = (p.copy(1), SplitSide::Left);
    let step = Step::take(p.w, Action::SplitBeside { tab, side });
    assert_eq!(step.w.state.tabs[&sleeping].url, PAGE);
    assert_eq!(step.explained(), []);
}

#[test]
fn a_page_replaced_by_opening_its_pin_is_lost_without_its_entry() {
    for kind in KINDS {
        for other in [OTHER, HOME] {
            for beside in [false, true] {
                let why = format!("{kind:?}, {other}, beside: {beside}");
                let mut p = Pins::asleep_on_two_pages(kind);
                p.visit(1, other);
                let tab = p.copy(0);
                let mut step = Step::take(
                    p.w,
                    match beside {
                        true => Action::SplitBeside {
                            tab: tab.clone(),
                            side: SplitSide::Left,
                        },
                        false => Action::ActivateTab { tab: tab.clone() },
                    },
                );
                assert_eq!(step.explained(), [], "{why}");
                Arc::make_mut(&mut step.w.state.closed).tabs.clear();
                assert_eq!(step.unexplained(), [tab], "{why}");
            }
        }
    }
}

#[test]
fn a_sleeping_pin_closed_with_its_window_lists_its_page() {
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
        assert_eq!(step.explained(), [], "{page}");
        let times = listed(&step.w.state).iter().filter(|u| **u == page).count();
        assert_eq!(times, 1, "{page}");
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
    p.w.act(Action::FocusWindow { window });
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
fn a_pins_home_is_lost_without_its_entry_when_a_split_ends_and_its_blank_page_stays() {
    for kind in [Kind::Row, Kind::TopApp] {
        for url in ["", "about:blank", OTHER] {
            let why = format!("{kind:?}, the split is on {url:?}");
            let mut p = Pins::new(kind);
            p.visit(0, HOME);
            let home = p.copy(0);
            let (half, ends) = split_in_window_two(&mut p, url);
            let tabs = &p.w.state.tabs;
            assert!(tabs[&home].page.has_page() && tabs[&half].page.has_page());
            assert_eq!((&*tabs[&home].url, &*tabs[&half].url), (HOME, url), "{why}");
            let mut step = Step::take(p.w, ends);
            assert_eq!(step.w.state.tabs[&home].url, url, "{why}");
            assert_eq!(step.explained(), [], "{why}");
            Arc::make_mut(&mut step.w.state.closed).tabs.clear();
            let lost: &[_] = if url == OTHER {
                &[]
            } else {
                &[(HOME.to_owned(), None)]
            };
            assert_eq!(step.explained(), lost, "{why}");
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

#[test]
fn closing_a_pin_with_many_other_tabs_keeps_its_page_in_the_list() {
    for kind in KINDS {
        for others in [49, 50, 60] {
            for pin_last in [false, true] {
                let why = format!("{kind:?}, {others} others, the pin closes last: {pin_last}");
                let mut w = World::new();
                let window = w.open();
                let pin = w.open_tab(&window, HOME);
                match kind {
                    Kind::Row => drop(w.set_pin(&pin, Some(TabPin::Row))),
                    Kind::TopApp => drop(w.set_pin(&pin, Some(TabPin::TILE))),
                    Kind::FolderTab => drop(w.act(Action::GroupTabs {
                        tabs: vec![pin.clone()],
                        name: "Docs".into(),
                        pinned: true,
                    })),
                }
                w.open_tab(&window, FRONT);
                go_to(&mut w, &pin, PAGE);
                let mut tabs: Vec<TabId> = (0..others)
                    .map(|i| w.open_tab(&window, &format!("https://other{i}.example/")))
                    .collect();
                tabs.insert(if pin_last { others } else { 0 }, pin);
                let step = Step::take(w, close(tabs));
                assert_eq!(step.explained(), [], "{why}");
                assert!(step.holds(PAGE), "{why}");
                let kept = listed(&step.w.state);
                assert!(kept.len() > others, "{why}: {}", kept.len());
            }
        }
    }
}

#[test]
fn separate_closes_still_push_the_oldest_page_off_the_list() {
    for in_the_same_millisecond in [1, 2, 51] {
        let mut w = World::new();
        let window = w.open();
        let first = w.open_tab(&window, PAGE);
        let others: Vec<TabId> = (0..50)
            .map(|i| w.open_tab(&window, &format!("https://other{i}.example/")))
            .collect();
        let moment = w.now;
        for (at, tab) in std::iter::once(first).chain(others).enumerate() {
            if at < in_the_same_millisecond {
                w.now = moment;
            }
            w.act(close(vec![tab]));
        }
        let entries = &w.state.closed.tabs;
        let same = entries
            .iter()
            .filter(|c| c.closed_at == entries[0].closed_at);
        assert_eq!(same.count(), in_the_same_millisecond.max(2) - 1);
        let kept = listed(&w.state);
        assert_eq!(kept.len(), 50, "{in_the_same_millisecond}");
        assert!(!kept.contains(&PAGE), "{in_the_same_millisecond}");
    }
}

#[test]
fn a_page_listed_while_loading_drops_the_oldest_closed_tab() {
    for closed_before in [3, 50] {
        let mut w = World::new();
        let one = w.open();
        let pin = w.open_tab(&one, "https://home.test/");
        w.set_pin(&pin, Some(TabPin::TILE));
        for n in 0..closed_before {
            let tab = w.open_tab(&one, &format!("https://closed.test/{n}"));
            w.act(Action::CloseTabs {
                tabs: vec![tab],
                last_closes_window: false,
            });
        }
        let two = w.open();
        let copy = w
            .order(&two)
            .into_iter()
            .find(|id| w.state.tabs[id].pin_key() == pin.as_str())
            .unwrap();
        w.act(Action::FocusWindow { window: one });
        let tab = Arc::make_mut(Arc::make_mut(&mut w.state.tabs).get_mut(&copy).unwrap());
        tab.pinned_url = Some("https://old-home.test/".into());
        tab.url = PAGE.into();
        let loaded = reloaded(&w.state, w.now + 1);
        let listed: Vec<_> = loaded
            .closed
            .tabs
            .iter()
            .map(|c| c.tab.url.as_str())
            .collect();
        assert_eq!(listed.last(), Some(&PAGE), "{listed:?}");
        assert_eq!(listed.len(), (closed_before + 1).min(50));
        let oldest = (closed_before + 1).saturating_sub(50);
        assert_eq!(listed[0], format!("https://closed.test/{oldest}"));
    }
}

#[test]
fn starting_fresh_with_a_full_list_drops_the_oldest_closed_tab() {
    for closed_before in [0, 49, 50] {
        let mut w = World::new();
        let window = w.open();
        let pin = w.open_tab(&window, HOME);
        w.set_pin(&pin, Some(TabPin::TILE));
        for n in 0..closed_before {
            let tab = w.open_tab(&window, &format!("https://closed.test/{n}"));
            w.act(close(vec![tab]));
        }
        w.open();
        w.set_setting("restoreSession", false);
        go_to(&mut w, &pin, PAGE);
        let loaded = reloaded(&w.state, w.now + 1);
        let kept = listed(&loaded);
        assert_eq!(kept.last(), Some(&PAGE), "{closed_before}");
        assert_eq!(kept.len(), (closed_before + 1).min(50), "{closed_before}");
    }
}
