use crate::common::{World, check_invariants};
use ardia_state::actions::{Action, PageUpdate};
use ardia_state::ids::SplitId;
use ardia_state::model::{Orientation, TabPin};
use ardia_state::{TabId, WindowId};

const OWN: &str = "https://own.test/";
const AWAY: &str = "https://away.test/";
const OTHER: &str = "https://other.test/";

fn goes_to(w: &mut World, tab: &TabId, url: &str) {
    w.act(Action::ActivateTab { tab: tab.clone() });
    w.act(Action::UpdatePage {
        tab: tab.clone(),
        update: PageUpdate {
            url: Some(url.into()),
            ..PageUpdate::default()
        },
    });
}

fn rows_of(w: &World, window: &WindowId, key: &str) -> Vec<TabId> {
    let mut rows = w.order(window);
    rows.retain(|id| w.state.tabs[id].pin_key() == key);
    rows
}

fn split_in_window_two(w: &mut World, half: &TabId, two: &WindowId, page: Option<&str>) {
    let beside = w.open_tab(two, "https://beside.test/");
    w.act(Action::SplitTabs {
        tabs: vec![half.clone(), beside],
        orientation: Orientation::Horizontal,
    });
    if let Some(page) = page {
        goes_to(w, half, page);
    }
    w.open_tab(two, "https://front.test/");
}

#[test]
fn closing_a_shared_tab_leaves_the_page_of_a_split_half_alone() {
    for page in [None, Some(OWN), Some(AWAY)] {
        for unpinned_first in [false, true] {
            for close_beside_the_split in [true, false] {
                let case = format!(
                    "opened on {page:?}, unpinned first: {unpinned_first}, here: {close_beside_the_split}"
                );
                let mut w = World::new();
                w.set_setting("shareTabsAcrossWindows", true);
                let one = w.open();
                let tab = w.open_tab(&one, OWN);
                w.set_pin(&tab, Some(TabPin::TILE));
                let two = w.open();
                let half = rows_of(&w, &two, tab.as_str()).remove(0);
                split_in_window_two(&mut w, &half, &two, page);
                if unpinned_first {
                    w.set_pin(&half, None);
                    goes_to(&mut w, &tab, OTHER);
                } else {
                    goes_to(&mut w, &tab, OTHER);
                    w.set_pin(&half, None);
                }
                w.act(Action::SleepTabs {
                    tabs: vec![half.clone()],
                });
                let shown = page.unwrap_or(OWN);
                assert_eq!(w.state.tabs[&half].url, shown, "{case}");
                assert!(w.state.split_of(half.as_str()).is_some(), "{case}");
                let row = w
                    .order(&two)
                    .into_iter()
                    .find(|id| w.state.tabs[id].url == OTHER)
                    .unwrap_or_else(|| panic!("window two lists the shared tab: {case}"));

                w.act(Action::CloseTabs {
                    tabs: vec![if close_beside_the_split { row } else { tab }],
                    last_closes_window: false,
                });
                check_invariants(&w.state);
                let kept = w.state.tabs.get(&half).map(|t| t.url.as_str());
                assert_eq!(kept, Some(shown), "{case}");
                assert!(w.state.split_of(half.as_str()).is_some(), "{case}");
                assert!(w.state.tabs.values().all(|t| t.url != OTHER), "{case}");
                assert!(w.state.closed.snapshots().any(|t| t.url == OTHER), "{case}");
            }
        }
    }
}

#[test]
fn a_split_half_keeps_its_page_when_its_tab_was_unpinned_in_a_window_that_never_opened_it() {
    for page in [OWN, AWAY] {
        let mut w = World::new();
        w.set_setting("shareTabsAcrossWindows", true);
        let two = w.open();
        let half = w.open_tab(&two, OWN);
        w.set_pin(&half, Some(TabPin::TILE));
        let one = w.open();
        let elsewhere = rows_of(&w, &one, half.as_str()).remove(0);
        split_in_window_two(&mut w, &half, &two, Some(page));
        w.set_pin(&elsewhere, None);
        w.act(Action::SleepTabs {
            tabs: vec![half.clone()],
        });
        goes_to(&mut w, &elsewhere, OTHER);
        let row = w
            .order(&two)
            .into_iter()
            .find(|id| w.state.tabs[id].url == OTHER)
            .unwrap_or_else(|| panic!("window two lists the shared tab: {page}"));
        assert_eq!(w.state.tabs[&half].url, page);

        w.act(Action::CloseTabs {
            tabs: vec![row],
            last_closes_window: false,
        });
        check_invariants(&w.state);
        let kept = w.state.tabs.get(&half).map(|t| t.url.as_str());
        assert_eq!(kept, Some(page));
        assert!(w.state.split_of(half.as_str()).is_some(), "{page}");
        assert!(w.state.closed.snapshots().any(|t| t.url == OTHER), "{page}");
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    Exit,
    TakeOutThisHalf,
    TakeOutTheOther,
    CloseTheOther,
    TearOffThisHalf,
    TearOffTheOther,
    MoveThisHalf,
    MoveTheOther,
    ReplaceThisHalf,
    DragIntoThePins,
    DragIntoThePinsWithItsRow,
    PinBoth,
    PinThisHalf,
    PinAsFolder,
}

const ENDS: [End; 14] = [
    End::Exit,
    End::TakeOutThisHalf,
    End::TakeOutTheOther,
    End::CloseTheOther,
    End::TearOffThisHalf,
    End::TearOffTheOther,
    End::MoveThisHalf,
    End::MoveTheOther,
    End::ReplaceThisHalf,
    End::DragIntoThePins,
    End::DragIntoThePinsWithItsRow,
    End::PinBoth,
    End::PinThisHalf,
    End::PinAsFolder,
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
    NeverOpened,
    Opened,
    OpenedBesideTheSplit,
}

const ROWS: [Row; 3] = [Row::NeverOpened, Row::Opened, Row::OpenedBesideTheSplit];

fn end_of(
    end: End,
    split: SplitId,
    [half, beside]: [TabId; 2],
    [front, row]: [TabId; 2],
    other: &WindowId,
) -> Action {
    let both = vec![half.clone(), beside.clone()];
    match end {
        End::Exit => Action::Unsplit { split },
        End::TakeOutThisHalf => Action::RemoveFromSplit { tab: half },
        End::TakeOutTheOther => Action::RemoveFromSplit { tab: beside },
        End::CloseTheOther => Action::CloseTabs {
            tabs: vec![beside],
            last_closes_window: false,
        },
        End::TearOffThisHalf => Action::TearOffTabs {
            tabs: vec![half],
            frame: None,
        },
        End::TearOffTheOther => Action::TearOffTabs {
            tabs: vec![beside],
            frame: None,
        },
        End::MoveThisHalf => Action::MoveTabs {
            tabs: vec![half],
            window: other.clone(),
            before: None,
        },
        End::MoveTheOther => Action::MoveTabs {
            tabs: vec![beside],
            window: other.clone(),
            before: None,
        },
        End::ReplaceThisHalf => Action::ReplaceSplitPane {
            pane: half,
            tab: front,
        },
        End::DragIntoThePins => Action::DropPinnedRows {
            tabs: both,
            before: None,
        },
        End::DragIntoThePinsWithItsRow => Action::DropPinnedRows {
            tabs: vec![half, row],
            before: None,
        },
        End::PinBoth => Action::PinTabs {
            tabs: both,
            pin: Some(TabPin::Row),
        },
        End::PinThisHalf => Action::SetPin {
            tab: half,
            pin: Some(TabPin::Row),
        },
        End::PinAsFolder => Action::GroupTabs {
            tabs: both,
            name: "Docs".into(),
            pinned: true,
        },
    }
}

#[test]
fn a_split_that_ends_keeps_its_page_and_the_one_its_tab_shows_in_the_list() {
    let listed = |w: &World, window: &WindowId, page: &str| {
        let order = w.order(window).into_iter();
        let rows = order.filter(|id| w.state.split_of(id.as_str()).is_none());
        rows.filter(|id| w.state.tabs[id].url == page)
            .collect::<Vec<_>>()
    };
    let mut wrong = Vec::new();
    for end in ENDS {
        for row in ROWS {
            for asleep in [false, true] {
                let case = format!("{end:?}, {row:?}, split asleep: {asleep}");
                let mut w = World::new();
                w.set_setting("shareTabsAcrossWindows", true);
                let two = w.open();
                let half = w.open_tab(&two, OWN);
                w.set_pin(&half, Some(TabPin::TILE));
                let one = w.open();
                let elsewhere = rows_of(&w, &one, half.as_str()).remove(0);
                split_in_window_two(&mut w, &half, &two, Some(AWAY));
                w.set_pin(&elsewhere, None);
                if asleep {
                    let tabs = vec![half.clone()];
                    w.act(Action::SleepTabs { tabs });
                }
                let opened_in = match row {
                    Row::NeverOpened => None,
                    Row::Opened => Some(&one),
                    Row::OpenedBesideTheSplit => Some(&two),
                };
                if let Some(window) = opened_in {
                    let tab = listed(&w, window, OWN).remove(0);
                    w.act(Action::ActivateTab { tab });
                    let tab = w.active(window);
                    goes_to(&mut w, &tab, OTHER);
                }
                let own = if opened_in.is_some() { OTHER } else { OWN };
                let split = w.state.split_of(half.as_str()).cloned().expect(&case);
                assert_eq!(w.state.tabs[&half].url, AWAY, "{case}");
                for window in [&one, &two] {
                    assert_eq!(listed(&w, window, own).len(), 1, "{case}: {window}");
                }
                let mut panes = split.tab_ids().into_iter();
                let beside = panes.find(|id| *id != half).expect("the other half");
                let rest =
                    ["https://front.test/", own].map(|page| listed(&w, &two, page).remove(0));

                let ended = w.act(end_of(end, split.id.clone(), [half, beside], rest, &one));
                if end == End::TearOffThisHalf {
                    let window = ended.window.expect("a window of its own");
                    assert_eq!(w.active_url(&window), AWAY, "{case}");
                }
                check_invariants(&w.state);
                for page in [AWAY, own] {
                    let times = [&one, &two].map(|window| {
                        let order = w.order(window);
                        let shown = order.iter().filter(|id| w.state.tabs[*id].url == page);
                        shown.count()
                    });
                    let closed = end == End::ReplaceThisHalf && page == AWAY;
                    let kept = if closed {
                        w.state.closed.snapshots().any(|t| t.url == page)
                    } else {
                        times == [1, 1]
                    };
                    if !kept {
                        wrong.push(format!("{case}: {page} is listed {times:?} times"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
