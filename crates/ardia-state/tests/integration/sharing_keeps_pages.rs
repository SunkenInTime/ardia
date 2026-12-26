use crate::common::{World, check_invariants};
use ardia_state::actions::{Action, PageUpdate};
use ardia_state::model::{Orientation, TabPin};
use ardia_state::{TabId, WindowId};

const FIRST: &str = "https://first.test/";
const SECOND: &str = "https://second.test/";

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

fn copy_in(w: &World, window: &WindowId, tab: &TabId) -> TabId {
    w.order(window)
        .into_iter()
        .find(|id| w.state.tabs[id].pin_key() == tab.as_str())
        .expect("the window lists the pinned tab")
}

fn open_times(w: &World, url: &str) -> usize {
    w.state.tabs.values().filter(|t| t.url == url).count()
}

#[test]
fn turning_sharing_on_and_off_keeps_the_page_of_each_window() {
    let mut w = World::new();
    let one = w.open();
    let tab = w.open_tab(&one, FIRST);
    w.set_pin(&tab, Some(TabPin::TILE));
    goes_to(&mut w, &tab, SECOND);
    let two = w.open();
    let copy = copy_in(&w, &two, &tab);
    w.set_pin(&copy, None);
    assert_eq!([FIRST, SECOND].map(|url| open_times(&w, url)), [1, 1]);
    for (shared, times) in [(true, 2), (false, 1)] {
        w.set_setting("shareTabsAcrossWindows", shared);
        check_invariants(&w.state);
        assert_eq!(
            [FIRST, SECOND].map(|url| open_times(&w, url)),
            [times; 2],
            "shared: {shared}"
        );
    }
}

#[test]
fn unpinning_with_tabs_shared_keeps_the_page_of_each_window() {
    let mut w = World::new();
    w.set_setting("shareTabsAcrossWindows", true);
    let one = w.open();
    let tab = w.open_tab(&one, FIRST);
    w.set_pin(&tab, Some(TabPin::TILE));
    let two = w.open();
    let copy = copy_in(&w, &two, &tab);
    w.act(Action::SetPinnedUrl {
        tab: copy.clone(),
        url: Some("https://home.test/".into()),
    });
    goes_to(&mut w, &tab, SECOND);
    assert_eq!(w.state.tabs[&copy].url, FIRST);
    w.set_pin(&copy, None);
    check_invariants(&w.state);
    assert_eq!([FIRST, SECOND].map(|url| open_times(&w, url)), [2, 2]);
}

#[test]
fn a_pin_no_window_opened_is_still_one_tab_when_it_is_unpinned() {
    let mut w = World::new();
    w.set_setting("shareTabsAcrossWindows", true);
    let one = w.open();
    let tab = w.open_tab(&one, "https://home.test/");
    w.set_pin(&tab, Some(TabPin::Row));
    let two = w.open();
    goes_to(&mut w, &tab, FIRST);
    w.set_pin(&tab, None);
    check_invariants(&w.state);
    for window in [&one, &two] {
        let listed: Vec<String> = w
            .order(window)
            .iter()
            .map(|id| w.state.tabs[id].url.clone())
            .filter(|url| !url.is_empty())
            .collect();
        assert_eq!(listed, [FIRST]);
    }
}

#[test]
fn unpinning_keeps_the_page_a_split_in_another_window_shows() {
    for pin in [TabPin::TILE, TabPin::Row] {
        for asleep in [false, true] {
            for last in ["close one", "close two", "end the split"] {
                let case = format!("{pin:?}, first asleep: {asleep}, {last}");
                let mut w = World::new();
                w.set_setting("shareTabsAcrossWindows", true);
                let one = w.open();
                let tab = w.open_tab(&one, "https://home.test/");
                w.set_pin(&tab, Some(pin.clone()));
                let two = w.open();
                let copy = copy_in(&w, &two, &tab);
                w.act(Action::ActivateTab { tab: copy });
                let beside = w.open_tab(&two, "https://beside.test/");
                let half = copy_in(&w, &two, &tab);
                w.act(Action::SplitTabs {
                    tabs: vec![half.clone(), beside],
                    orientation: Orientation::Horizontal,
                });
                goes_to(&mut w, &half, SECOND);
                let mine = copy_in(&w, &one, &tab);
                goes_to(&mut w, &mine, FIRST);
                if asleep {
                    w.open_tab(&one, "https://rest.test/");
                    w.act(Action::SleepTabs {
                        tabs: vec![mine.clone()],
                    });
                }
                w.set_pin(&mine, None);
                check_invariants(&w.state);
                let split = w.state.split_of(half.as_str()).map(|s| s.id.clone());
                assert_eq!(split.is_some(), pin == TabPin::TILE, "{case}");
                let last_step = match last {
                    "close one" => Some(Action::CloseWindow {
                        window: one.clone(),
                    }),
                    "close two" => Some(Action::CloseWindow {
                        window: two.clone(),
                    }),
                    _ => split.map(|split| Action::Unsplit { split }),
                };
                if let Some(step) = last_step {
                    w.act(step);
                }
                check_invariants(&w.state);
                let closed = &w.state.closed;
                for url in [FIRST, SECOND] {
                    let kept = open_times(&w, url) > 0 || closed.snapshots().any(|t| t.url == url);
                    assert!(kept, "{case}: {url}");
                }
            }
        }
    }
}
