use crate::common::{World, check_invariants};
use ardia_state::actions::{Action, PageUpdate};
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
