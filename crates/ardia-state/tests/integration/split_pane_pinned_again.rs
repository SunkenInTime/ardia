use crate::common::{World, check_invariants, lost_for_good, reloaded};
use ardia_state::actions::{Action, PageUpdate};
use ardia_state::closed::ClosedTab;
use ardia_state::ids::{SplitId, TabId, WindowId};
use ardia_state::model::{TabPage, TabPin};
use ardia_state::splits::SplitSide;
use ardia_state::tabs::Tab;
use std::sync::Arc;

const HOME: &str = "https://home.example/";
const NEXT: &str = "https://home.example/next";
const LATER: &str = "https://home.example/later";
const AWAY: &str = "https://away.example/";
const BESIDE: &str = "https://beside.example/";
const FRONT: &str = "https://front.example/";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pinned {
    Row,
    TopApp,
    Folder,
}

const PINNED: [Pinned; 3] = [Pinned::Row, Pinned::TopApp, Pinned::Folder];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pane {
    AtHome,
    Away,
    HomeAsleep,
    AwayAsleep,
}

const PANES: [Pane; 4] = [Pane::AtHome, Pane::Away, Pane::HomeAsleep, Pane::AwayAsleep];

#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    Close,
    CloseInFront,
    CloseOthers,
    CloseElsewhere,
    CloseSynced,
    Unsplit,
    TakeOut,
    TakeOther,
    TearOff,
    TearOffPane,
    MovePane,
    Forget,
}

const ENDS: [End; 12] = [
    End::Close,
    End::CloseInFront,
    End::CloseOthers,
    End::CloseElsewhere,
    End::CloseSynced,
    End::Unsplit,
    End::TakeOut,
    End::TakeOther,
    End::TearOff,
    End::TearOffPane,
    End::MovePane,
    End::Forget,
];

impl End {
    fn moves_the_pane(self) -> bool {
        matches!(self, End::TearOffPane | End::MovePane)
    }
}

fn go_to(w: &mut World, tab: &TabId, url: &str) {
    let update = PageUpdate {
        url: Some(url.into()),
        loading: Some(false),
        ..PageUpdate::default()
    };
    let tab = tab.clone();
    w.act(Action::UpdatePage { tab, update });
}

fn show(w: &mut World, tab: &TabId) {
    w.act(Action::ActivateTab { tab: tab.clone() });
    let shown = &w.state.tabs[tab];
    if !shown.page.has_page() {
        let url = shown.url.clone();
        go_to(w, tab, &url);
    }
}

fn pin(w: &mut World, tab: &TabId, how: Pinned) {
    match how {
        Pinned::Row => {
            w.set_pin(tab, Some(TabPin::Row));
        }
        Pinned::TopApp => {
            w.set_pin(tab, Some(TabPin::TILE));
        }
        Pinned::Folder => {
            let tabs = vec![tab.clone()];
            if w.state.group_of(tab.as_str()).is_some() {
                w.act(Action::RemoveFromGroups { tabs: tabs.clone() });
            }
            w.act(Action::GroupTabs {
                tabs,
                name: "Docs".into(),
                pinned: true,
            });
        }
    }
    assert!(w.state.in_pinned_container(tab.as_str()), "{how:?}");
}

fn is_open(w: &World, url: &str) -> bool {
    w.state.tabs.values().any(|t| t.url == url)
}

fn listed(w: &World) -> Vec<&str> {
    let closed = w.state.closed.tabs.iter();
    closed.map(|c| c.tab.url.as_str()).collect()
}

fn act_and_lose_nothing(w: &mut World, action: Action, why: &str) {
    let before = w.state.clone();
    w.act(action.clone());
    check_invariants(&w.state);
    let lost = lost_for_good(&before, &action, &w.state, w.now);
    assert!(lost.is_empty(), "{why}: lost {lost:?}");
}

struct Split {
    w: World,
    one: WindowId,
    two: WindowId,
    again: TabId,
    pane: TabId,
    beside: TabId,
    front: TabId,
    split: SplitId,
}

impl Split {
    fn with_pane_pinned_again(first: Pinned, again: Pinned, pane_page: Pane) -> Self {
        let mut w = World::new();
        let one = w.open();
        let pinned = w.open_tab(&one, HOME);
        pin(&mut w, &pinned, first);
        let two = w.open();
        let beside = w.open_tab(&two, BESIDE);
        let front = w.open_tab(&two, FRONT);
        w.open_tab(&one, FRONT);
        w.act(Action::SleepTabs {
            tabs: vec![pinned.clone()],
        });
        let copy = |w: &World, window: &WindowId| {
            let mut tabs = w.order(window).into_iter();
            let copy = tabs.find(|t| w.state.tabs[t].pin_key() == pinned.as_str());
            copy.expect("both windows list the pin")
        };
        for window in [&two, &one, &two] {
            w.act(Action::FocusWindow {
                window: window.clone(),
            });
            let tab = copy(&w, window);
            show(&mut w, &tab);
            let shown = w.active(window);
            show(&mut w, &shown);
        }
        let pane = w.active(&two);
        assert_ne!(pane, pinned, "the pane is the copy");
        w.act(Action::DropIntoSplit {
            tab: pane.clone(),
            anchor: beside.clone(),
            side: SplitSide::Right,
        });
        assert!(!w.state.in_pinned_container(pane.as_str()));
        show(&mut w, &pinned);
        go_to(&mut w, &pinned, NEXT);
        pin(&mut w, &pinned, again);
        w.act(Action::FocusWindow {
            window: two.clone(),
        });
        show(&mut w, &beside);
        show(&mut w, &pane);
        if matches!(pane_page, Pane::Away | Pane::AwayAsleep) {
            go_to(&mut w, &pane, AWAY);
        }
        if matches!(pane_page, Pane::HomeAsleep | Pane::AwayAsleep) {
            show(&mut w, &front);
            w.act(Action::SleepTabs {
                tabs: vec![pane.clone(), beside.clone()],
            });
        }
        let split = w.state.split_of(pane.as_str()).expect("a split").id.clone();
        Self {
            w,
            one,
            two,
            again: pinned,
            pane,
            beside,
            front,
            split,
        }
    }

    fn page(&self) -> String {
        self.w.state.tabs[&self.pane].url.clone()
    }

    fn ending(&mut self, how: End) -> Action {
        if how == End::CloseInFront {
            let tab = self.beside.clone();
            self.w.act(Action::ActivateTab { tab });
        }
        let beside = self.beside.clone();
        let close = |tabs| Action::CloseTabs {
            tabs,
            last_closes_window: false,
        };
        match how {
            End::Close | End::CloseInFront => close(vec![beside]),
            End::CloseOthers => close(vec![beside, self.front.clone()]),
            End::CloseElsewhere => Action::CloseTabsClosedElsewhere { tabs: vec![beside] },
            End::CloseSynced => Action::CloseSyncedTabs { tabs: vec![beside] },
            End::Unsplit => Action::Unsplit {
                split: self.split.clone(),
            },
            End::TakeOut => Action::RemoveFromSplit {
                tab: self.pane.clone(),
            },
            End::TakeOther => Action::RemoveFromSplit { tab: beside },
            End::TearOff => Action::TearOffTabs {
                tabs: vec![beside],
                frame: None,
            },
            End::TearOffPane => Action::TearOffTabs {
                tabs: vec![self.pane.clone()],
                frame: None,
            },
            End::MovePane => Action::MoveTab {
                tab: self.pane.clone(),
                window: self.one.clone(),
                index: self.w.order(&self.one).len(),
            },
            End::Forget => Action::ForgetTabs { tabs: vec![beside] },
        }
    }

    fn end(&mut self, how: End, why: &str) {
        let action = self.ending(how);
        act_and_lose_nothing(&mut self.w, action, why);
    }
}

fn every_case(mut check: impl FnMut(Split, End, &str)) {
    for first in [Pinned::Row, Pinned::Folder] {
        for again in PINNED {
            for pane in PANES {
                for end in ENDS {
                    let why = format!("{first:?}, again as {again:?}, {pane:?}, {end:?}");
                    let split = Split::with_pane_pinned_again(first, again, pane);
                    check(split, end, &why);
                }
            }
        }
    }
}

#[test]
fn a_pane_stays_open_as_a_regular_tab_when_its_pin_was_pinned_again() {
    every_case(|mut s, end, why| {
        let page = s.page();
        let pinned = |s: &Split| {
            let tabs = s.w.state.tabs.values();
            let pins = tabs.filter(|t| s.w.state.in_pinned_container(t.id.as_str()));
            let pins = pins.map(|t| (t.window_id.clone(), t.pin_key().to_owned(), t.url.clone()));
            pins.collect::<std::collections::BTreeSet<_>>()
        };
        let pins = pinned(&s);
        s.end(end, why);
        let pane = s.w.state.tabs.get(&s.pane);
        let pane = pane.unwrap_or_else(|| panic!("{why}: the pane is gone"));
        assert_eq!(pane.url, page, "{why}");
        assert_eq!(pane.window_id != s.two, end.moves_the_pane(), "{why}");
        assert_eq!((&pane.pin, &pane.pinned_url), (&None, &None), "{why}");
        assert_eq!(pane.pin_key(), s.pane.as_str(), "{why}: a tab of its own");
        assert!(!s.w.state.in_pinned_container(s.pane.as_str()), "{why}");
        assert!(!listed(&s.w).contains(&page.as_str()), "{why}");
        let gone: Vec<_> = pins.difference(&pinned(&s)).cloned().collect();
        assert!(gone.is_empty(), "{why}: {gone:?}");
        let open = s.w.state.tabs.values().filter(|t| t.url == page);
        assert_eq!(open.count(), 1, "{why}");
        check_invariants(&reloaded(&s.w.state, s.w.now));
    });
}

#[test]
fn a_blank_pane_leaves_the_page_of_the_tab_pinned_again_alone() {
    for again in PINNED {
        for end in ENDS {
            let why = format!("again as {again:?}, {end:?}");
            let mut s = Split::with_pane_pinned_again(Pinned::Row, again, Pane::AtHome);
            go_to(&mut s.w, &s.pane.clone(), "about:blank");
            s.end(end, &why);
            let pin = &s.w.state.tabs[&s.again];
            assert_eq!(pin.url, NEXT, "{why}");
            assert!(pin.page.has_page(), "{why}");
            assert!(!listed(&s.w).contains(&NEXT), "{why}");
        }
    }
}

fn same_page_goes_back(first: Pinned, again: Pinned, end: End, asleep: bool, shared: bool) {
    let why = format!("{first:?}, again as {again:?}, {end:?}, {asleep}, shared: {shared}");
    let mut s = Split::with_pane_pinned_again(first, again, Pane::AtHome);
    go_to(&mut s.w, &s.pane.clone(), NEXT);
    if asleep {
        show(&mut s.w, &s.front.clone());
        s.w.act(Action::SleepTabs {
            tabs: vec![s.pane.clone(), s.beside.clone()],
        });
    }
    s.w.set_setting("shareTabsAcrossWindows", shared);
    s.end(end, &why);
    let regular = s.w.state.tabs.values().filter(|t| t.url == NEXT);
    let regular = regular.filter(|t| !s.w.state.in_pinned_container(t.id.as_str()));
    assert_eq!(regular.count(), 0, "{why}: the page is doubled");
    assert!(is_open(&s.w, NEXT), "{why}");
    assert!(!listed(&s.w).contains(&NEXT), "{why}: listed though open");
}

#[test]
fn a_pane_on_the_same_page_as_its_pin_goes_back_into_it() {
    for end in ENDS.into_iter().filter(|end| !end.moves_the_pane()) {
        for first in [Pinned::Row, Pinned::Folder] {
            for again in PINNED {
                for asleep in [false, true] {
                    for shared in [false, true] {
                        same_page_goes_back(first, again, end, asleep, shared);
                    }
                }
            }
        }
    }
}

fn edit(w: &mut World, tab: &TabId, change: impl FnOnce(&mut Tab)) {
    let tabs = Arc::make_mut(&mut w.state.tabs);
    change(Arc::make_mut(tabs.get_mut(tab).expect("a tab")));
}

#[test]
fn two_panes_that_go_with_their_closed_pin_share_one_entry_beside_its_own() {
    let mut s = Split::with_pane_pinned_again(Pinned::Row, Pinned::Row, Pane::AtHome);
    let key = s.w.state.tabs[&s.again].pin_key().to_owned();
    let mut in_two = s.w.order(&s.two).into_iter();
    let second = in_two.find(|t| s.w.state.tabs[t].pin_key() == key && *t != s.pane);
    let second = second.expect("window two lists the pin again");
    let another = s.w.open_tab(&s.two.clone(), "https://another.example/");
    s.w.act(Action::DropIntoSplit {
        tab: second.clone(),
        anchor: another.clone(),
        side: SplitSide::Right,
    });
    let again = s.again.clone();
    for tab in [&s.pane, &second, &again] {
        edit(&mut s.w, tab, |t| {
            t.url = AWAY.into();
            t.page = TabPage::ASLEEP;
        });
    }
    show(&mut s.w, &s.front.clone());
    pin(&mut s.w, &again, Pinned::Row);
    let tabs = vec![s.beside.clone(), another, again];
    s.w.act(Action::CloseSyncedTabs { tabs });
    check_invariants(&s.w.state);
    assert!(!is_open(&s.w, AWAY), "both panes went with their pin");
    let entries = s.w.state.closed.tabs.iter();
    let entries: Vec<_> = entries.filter(|c| c.tab.url == AWAY).collect();
    let of_the_pin = |c: &&&ClosedTab| c.tab_id.as_ref() == Some(&s.again);
    assert_eq!(entries.iter().filter(of_the_pin).count(), 1);
    assert_eq!(entries.len(), 2, "one more for both panes");
}

#[test]
fn a_pin_with_the_same_key_in_another_profile_leaves_the_pane_its_pin() {
    let mut w = World::new();
    let window = w.open();
    let work = w.create_profile("Work");
    let pane = w.open_tab(&window, HOME);
    w.set_pin(&pane, Some(TabPin::Row));
    let beside = w.open_tab(&window, BESIDE);
    w.act(Action::DropIntoSplit {
        tab: pane.clone(),
        anchor: beside.clone(),
        side: SplitSide::Right,
    });
    let other = w.tab_in(&window, &work, NEXT);
    edit(&mut w, &other, |t| {
        t.pin = Some(TabPin::Row);
        t.pinned_url = Some(NEXT.into());
        t.pin_key = Some(pane.to_string());
    });
    act_and_lose_nothing(
        &mut w,
        Action::RemoveFromSplit { tab: beside },
        "two profiles",
    );
    assert!(w.state.tabs[&pane].is_pinned(), "nothing took its pin here");
}

#[test]
fn a_pane_in_a_pinned_folder_leaves_it_when_its_own_pin_was_pinned_again() {
    let mut w = World::new();
    let window = w.open();
    let member = w.open_tab(&window, BESIDE);
    pin(&mut w, &member, Pinned::Folder);
    let pane = w.open_tab(&window, HOME);
    w.set_pin(&pane, Some(TabPin::Row));
    w.act(Action::DropIntoSplit {
        tab: pane.clone(),
        anchor: member.clone(),
        side: SplitSide::Right,
    });
    assert!(w.state.group_of(pane.as_str()).is_some(), "in the folder");
    let again = w.open_tab(&window, NEXT);
    edit(&mut w, &pane, |t| t.pin_key = Some("own".into()));
    edit(&mut w, &again, |t| t.pin_key = Some(pane.to_string()));
    w.set_pin(&again, Some(TabPin::Row));
    act_and_lose_nothing(
        &mut w,
        Action::RemoveFromSplit { tab: pane.clone() },
        "a folder",
    );
    assert!(!w.state.in_pinned_container(pane.as_str()));
    assert_eq!(w.state.tabs[&pane].url, HOME);
    assert!(w.state.tabs[&again].is_pinned());
}

#[test]
fn the_lost_page_check_takes_a_pane_back_in_its_pin_for_kept_only_on_the_same_page() {
    let mut s = Split::with_pane_pinned_again(Pinned::Row, Pinned::TopApp, Pane::AtHome);
    go_to(&mut s.w, &s.pane.clone(), NEXT);
    show(&mut s.w, &s.front.clone());
    s.w.act(Action::SleepTabs {
        tabs: vec![s.pane.clone(), s.beside.clone()],
    });
    let before = s.w.state.clone();
    let close = s.ending(End::Close);
    s.w.act(close.clone());
    assert!(!s.w.state.tabs.contains_key(&s.pane), "back in its pin");
    assert!(lost_for_good(&before, &close, &s.w.state, s.w.now).is_empty());

    let mut elsewhere = s.w.state.clone();
    for t in Arc::make_mut(&mut elsewhere.tabs).values_mut() {
        if t.url == NEXT {
            Arc::make_mut(t).url = LATER.into();
        }
    }
    let lost = lost_for_good(&before, &close, &elsewhere, s.w.now);
    assert!(lost.contains(&s.pane), "{lost:?}");
}

#[test]
fn two_panes_from_one_pin_on_one_page_list_nothing_when_their_split_ends() {
    for asleep in [false, true] {
        for end in [End::Unsplit, End::TakeOther, End::TakeOut] {
            let why = format!("{end:?}, asleep: {asleep}");
            let mut s = Split::with_pane_pinned_again(Pinned::Row, Pinned::Row, Pane::AtHome);
            let key = s.w.state.tabs[&s.again].pin_key().to_owned();
            let in_two = s.w.order(&s.two).into_iter();
            let mut pins = in_two.filter(|t| s.w.state.tabs[t].pin_key() == key && *t != s.pane);
            let second = pins.next().expect("window two lists the pin again");
            s.w.act(Action::DropIntoSplit {
                tab: second.clone(),
                anchor: s.pane.clone(),
                side: SplitSide::Right,
            });
            for tab in [s.pane.clone(), second.clone()] {
                go_to(&mut s.w, &tab, NEXT);
            }
            if asleep {
                show(&mut s.w, &s.front.clone());
                let tabs = vec![s.pane.clone(), second, s.beside.clone()];
                s.w.act(Action::SleepTabs { tabs });
            }
            s.end(end, &why);
            assert!(is_open(&s.w, NEXT), "{why}");
            assert!(!listed(&s.w).contains(&NEXT), "{why}: listed though open");
        }
    }
}

#[test]
fn a_pane_of_three_stays_open_whenever_it_leaves_the_split() {
    for last in [End::Close, End::Unsplit, End::TakeOut, End::CloseElsewhere] {
        for first_out in [false, true] {
            let why = format!("{last:?}, another pane closed first: {first_out}");
            let mut s = Split::with_pane_pinned_again(Pinned::Row, Pinned::TopApp, Pane::AtHome);
            s.w.act(Action::DropIntoSplit {
                tab: s.front.clone(),
                anchor: s.pane.clone(),
                side: SplitSide::Right,
            });
            if first_out {
                let close = Action::CloseTabs {
                    tabs: vec![s.front.clone()],
                    last_closes_window: false,
                };
                act_and_lose_nothing(&mut s.w, close, &why);
            }
            s.end(last, &why);
            let pane = &s.w.state.tabs[&s.pane];
            assert_eq!((pane.url.as_str(), &pane.pin), (HOME, &None), "{why}");
            assert_eq!(s.w.state.tabs[&s.again].url, NEXT, "{why}");
        }
    }
}

#[test]
fn a_pane_taken_out_stays_beside_the_other_pane() {
    let mut s = Split::with_pane_pinned_again(Pinned::Row, Pinned::Row, Pane::AtHome);
    let another = s.w.open_tab(&s.two.clone(), "https://another.example/");
    s.w.set_pin(&another, Some(TabPin::Row));
    let first = s.w.open_tab(&s.two.clone(), "https://first.example/");
    s.w.act(Action::MoveTab {
        tab: first.clone(),
        window: s.two.clone(),
        index: 0,
    });
    s.end(End::TakeOut, "taken out");
    let order = s.w.order(&s.two);
    let at = |tab: &TabId| order.iter().position(|t| t == tab).expect("listed");
    assert_eq!(at(&s.pane).abs_diff(at(&s.beside)), 1, "{order:?}");
    assert!(at(&first) < at(&s.pane), "{order:?}");
}

fn in_a_folder_with_another_tab(pinned: bool) -> (World, WindowId, TabId, TabId, TabId) {
    let mut w = World::new();
    let window = w.open();
    let tab = w.open_tab(&window, HOME);
    let stays = w.open_tab(&window, FRONT);
    w.act(Action::GroupTabs {
        tabs: vec![tab.clone(), stays.clone()],
        name: "Docs".into(),
        pinned,
    });
    let beside = w.open_tab(&window, BESIDE);
    w.act(Action::DropIntoSplit {
        tab: tab.clone(),
        anchor: beside.clone(),
        side: SplitSide::Right,
    });
    assert!(w.state.group_of(tab.as_str()).is_none());
    (w, window, tab, stays, beside)
}

#[test]
fn a_pane_goes_back_to_its_folder_whether_or_not_it_is_still_pinned() {
    for was_pinned in [false, true] {
        for is_pinned in [false, true] {
            let why = format!("pinned before: {was_pinned}, now: {is_pinned}");
            let (mut w, _, tab, stays, beside) = in_a_folder_with_another_tab(was_pinned);
            let folder = w
                .state
                .group_of(stays.as_str())
                .expect("a folder")
                .id
                .clone();
            if was_pinned != is_pinned {
                w.act(Action::MoveGroup {
                    group: folder.clone(),
                    before: None,
                    pinned: is_pinned,
                    parent: None,
                });
            }
            let close = Action::CloseTabs {
                tabs: vec![beside],
                last_closes_window: false,
            };
            act_and_lose_nothing(&mut w, close, &why);
            let back = w.state.group_of(tab.as_str()).map(|g| g.id.clone());
            assert_eq!(back, Some(folder), "{why}");
            assert_eq!(w.state.tabs[&tab].url, HOME, "{why}");
        }
    }
}

#[test]
fn a_pane_goes_back_to_its_folder_unpinned_since_though_its_tab_is_pinned_again() {
    let (mut w, two, pane, stays, beside) = in_a_folder_with_another_tab(true);
    let one = w.open();
    let again = w.open_tab(&one, NEXT);
    let key = w.state.tabs[&pane].pin_key().to_owned();
    let tabs = Arc::make_mut(&mut w.state.tabs);
    Arc::make_mut(tabs.get_mut(&again).unwrap()).pin_key = Some(key);
    w.set_pin(&again, Some(TabPin::Row));
    let in_two = w.order(&two).into_iter().filter(|t| *t != pane);
    let pins = in_two.filter(|t| w.state.tabs[t].pin_key() == w.state.tabs[&again].pin_key());
    assert_eq!(pins.count(), 1, "pinned again in both windows");
    let folder = w.state.group_of(stays.as_str()).unwrap().id.clone();
    w.act(Action::MoveGroup {
        group: folder.clone(),
        before: None,
        pinned: false,
        parent: None,
    });
    let close = Action::CloseTabs {
        tabs: vec![beside],
        last_closes_window: false,
    };
    act_and_lose_nothing(&mut w, close, "the folder isn't pinned any more");
    let back = w.state.group_of(pane.as_str()).map(|g| g.id.clone());
    assert_eq!(back, Some(folder));
    assert_eq!(w.state.tabs[&pane].url, HOME);
    assert_eq!(w.state.tabs[&again].url, NEXT);
}

#[test]
fn the_page_of_the_tab_pinned_again_stays_within_reach() {
    for moved_on in [false, true] {
        every_case(|mut s, end, why| {
            let why = format!("{why}, moved on: {moved_on}");
            if moved_on {
                go_to(&mut s.w, &s.again.clone(), LATER);
            }
            s.end(end, &why);
            let mut homes = s.w.state.tabs.values().map(|t| t.pinned_url.as_deref());
            let page = if moved_on { LATER } else { NEXT };
            let leads_there = !moved_on && homes.any(|home| home == Some(NEXT));
            assert!(
                leads_there || is_open(&s.w, page) || listed(&s.w).contains(&page),
                "{why}"
            );
        });
    }
}

#[test]
fn a_pane_goes_back_to_its_pin_without_an_entry_when_nothing_else_was_pinned_there() {
    for first in [Pinned::Row, Pinned::Folder] {
        for end in ENDS.into_iter().filter(|end| !end.moves_the_pane()) {
            let why = format!("{first:?}, {end:?}");
            let mut s = Split::with_pane_pinned_again(first, Pinned::Row, Pane::AtHome);
            s.w.set_pin(&s.again.clone(), None);
            s.end(end, &why);
            assert!(s.w.state.in_pinned_container(s.pane.as_str()), "{why}");
            let home = s.w.state.tabs[&s.pane].pinned_url.as_deref();
            assert_eq!(home, Some(HOME), "{why}");
            assert!(!listed(&s.w).contains(&HOME), "{why}");
        }
    }
}

#[test]
fn closing_the_pane_too_or_its_window_lists_its_page() {
    for first in [Pinned::Row, Pinned::Folder] {
        for again in PINNED {
            for pane in PANES {
                let why = format!("{first:?}, again as {again:?}, {pane:?}");
                let mut s = Split::with_pane_pinned_again(first, again, pane);
                let (page, window) = (s.page(), s.two.clone());
                act_and_lose_nothing(&mut s.w, Action::CloseWindow { window }, &why);
                s.w.act(Action::ReopenClosed { window: None });
                assert!(is_open(&s.w, &page), "{why}: the window came back");

                let mut s = Split::with_pane_pinned_again(first, again, pane);
                let close = Action::CloseTabs {
                    tabs: vec![s.beside.clone(), s.front.clone(), s.pane.clone()],
                    last_closes_window: false,
                };
                act_and_lose_nothing(&mut s.w, close, &why);
                assert!(listed(&s.w).contains(&page.as_str()), "{why}");
            }
        }
    }
}
