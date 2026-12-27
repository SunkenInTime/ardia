use super::*;
use ardia_state::actions::same_address;
use ardia_state::model::PageKind;
use ardia_state::splits::SplitSide;
use ardia_state::tabs::{Tab, is_blank_address, is_new_tab_url};
use ardia_state::{PageUpdate, WindowId};

const HOME: &str = "https://pin.test/";
const NEXT: &str = "https://pin.test/next";
const BESIDE: &str = "https://beside.test/";
const FRONT: &str = "https://front.test/";

fn closed_by(action: &Action) -> Option<&[TabId]> {
    match action {
        Action::CloseTabs { tabs, .. } | Action::CloseTabsClosedElsewhere { tabs } => Some(tabs),
        _ => None,
    }
}

fn is_kept(after: &BrowserState, tab: &Tab) -> bool {
    let mut open = after.tabs.values();
    let mut listed = after.closed.tabs.iter();
    open.any(|t| {
        let home = t.pinned_url.as_deref();
        same_address(&t.url, &tab.url) || home.is_some_and(|home| same_address(home, &tab.url))
    }) || listed.any(|c| same_address(&c.tab.url, &tab.url))
}

fn pins_keep_their_address_when_a_pane_goes_back(before: &BrowserState, after: &BrowserState) {
    let from_pins = |s: &BrowserState| {
        let views = s.splits.values();
        let panes = views.flat_map(|v| v.origins.keys().cloned());
        panes.collect::<std::collections::HashSet<_>>()
    };
    if from_pins(before).is_subset(&from_pins(after)) {
        return;
    }
    let pinned = |s: &BrowserState, t: &Tab| s.in_pinned_container(t.id.as_str());
    for pin in before.tabs.values().filter(|t| pinned(before, t)) {
        let same = |t: &Tab| t.pin_key() == pin.pin_key() && t.profile_id == pin.profile_id;
        for now in after.tabs.values().filter(|t| same(t) && pinned(after, t)) {
            assert_eq!(
                now.pinned_url, pin.pinned_url,
                "a pane that left its split moved a pin"
            );
        }
    }
}

pub(super) fn check(before: &BrowserState, step: &Step, after: &BrowserState) {
    let Step::Apply(action) = step else { return };
    pins_keep_their_address_when_a_pane_goes_back(before, after);
    let Some(closed) = closed_by(action) else {
        return;
    };
    let has_a_page = |tab: &&Arc<Tab>| {
        !is_blank_address(&tab.url)
            && !is_new_tab_url(&tab.url)
            && !tab.live.peek
            && !matches!(tab.page.kind, PageKind::Frozen { .. })
    };
    let stays = before.tabs.values().filter(|t| !closed.contains(&t.id));
    for tab in stays.filter(has_a_page) {
        assert!(is_kept(after, tab), "closing {closed:?} lost {}", tab.url);
    }
}

fn load(tab: &TabId, url: &str) -> Action {
    Action::UpdatePage {
        tab: tab.clone(),
        update: PageUpdate {
            url: Some(url.into()),
            loading: Some(false),
            ..PageUpdate::default()
        },
    }
}

fn in_window<'a>(s: &'a BrowserState, window: &WindowId) -> Vec<&'a Arc<Tab>> {
    let order = s.windows.get(window).map_or(&[][..], |w| &w.tab_ids);
    order.iter().filter_map(|id| s.tabs.get(id)).collect()
}

fn pinned_tab_dragged_into_a_split(folder: bool) -> World {
    let mut w = World::new();
    let one = w.open();
    let first = w.active(&one);
    w.act(load(&first, HOME));
    w.act(if folder {
        group(std::slice::from_ref(&first), true)
    } else {
        pin(&first, Some(TabPin::Row))
    });
    let front = w.open_tab(&one, "https://other.test/");
    w.act(Action::SleepTabs {
        tabs: vec![first.clone()],
    });
    let two = w.open();
    let beside = w.active(&two);
    w.act(load(&beside, BESIDE));
    w.open_tab(&two, FRONT);
    let mut copy = first.clone();
    for window in [&two, &one, &two] {
        let tabs = in_window(&w.state, window);
        let tab = tabs.iter().find(|t| t.pin_key() == first.as_str());
        let tab = tab.expect("both windows list the pin").id.clone();
        w.act(Action::ActivateTab { tab });
        copy = w.active(window);
        w.act(load(&copy, HOME));
    }
    assert_ne!(copy, first, "the pane is the copy");
    w.act(close(&front, false));
    w.act(Action::DropIntoSplit {
        tab: copy,
        anchor: beside,
        side: SplitSide::Right,
    });
    w
}

fn moves(s: &BrowserState, a: &mut Vec<Action>) {
    let [one, two] = [0, 1].map(|at| s.window_order.get(at).cloned());
    if let Some(tab) = one.and_then(|one| s.active_tab(one.as_str()).cloned()) {
        if tab.url == HOME {
            a.push(load(&tab.id, NEXT));
        }
        let pinned = s.in_pinned_container(tab.id.as_str());
        for how in [Some(TabPin::Row), Some(TabPin::TILE), None] {
            if pinned == how.is_none() {
                a.push(pin(&tab.id, how));
            }
        }
    }
    let Some(two) = two else { return };
    let tabs = in_window(s, &two);
    let split = s.splits.values().find(|v| v.window_id == two);
    let panes = split.map(|v| v.tab_ids()).unwrap_or_default();
    for tab in &tabs {
        if panes.contains(&tab.id) || tab.url == FRONT {
            a.push(Action::ActivateTab {
                tab: tab.id.clone(),
            });
        }
        if panes.contains(&tab.id) {
            if tab.url == HOME {
                a.push(load(&tab.id, NEXT));
            }
            a.push(close(&tab.id, false));
            let mut beside = tabs.iter().filter(|t| !panes.contains(&t.id));
            if let Some(front) = beside.find(|t| t.url == FRONT) {
                a.push(Action::PutTabInPane {
                    pane: tab.id.clone(),
                    tab: front.id.clone(),
                });
            }
            a.push(Action::RemoveFromSplit {
                tab: tab.id.clone(),
            });
            let others = tabs.iter().filter(|t| t.id != tab.id && t.pin.is_none());
            a.push(Action::CloseTabs {
                tabs: others.map(|t| t.id.clone()).collect(),
                last_closes_window: false,
            });
        }
    }
    if let Some(view) = split {
        a.push(Action::Unsplit {
            split: view.id.clone(),
        });
        a.push(Action::CloseTabsClosedElsewhere {
            tabs: vec![panes[0].clone()],
        });
        if panes.iter().any(|p| s.tabs[p].page.has_page()) {
            a.push(Action::SleepTabs { tabs: panes });
        }
    }
}

fn pinned_again(s: &BrowserState) -> bool {
    s.splits.values().any(|v| {
        v.origins.iter().any(|(pane, origin)| {
            let key = origin.pin_key.as_deref().unwrap_or(pane.as_str());
            let mut tabs = s.tabs.values();
            tabs.any(|t| t.pin_key() == key && s.in_pinned_container(t.id.as_str()))
        })
    })
}

fn pane_left_by_a_close<'a>(m: &Search, n: &'a Node) -> Option<&'a Arc<Tab>> {
    let mut origins = m.seed.splits.values().flat_map(|v| v.origins.iter());
    let (pane, origin) = origins.next()?;
    let window = &m.seed.tabs[pane].window_id;
    let Step::Apply(last) = n.trace.last()?.as_ref() else {
        return None;
    };
    if !n.s.splits.is_empty() || closed_by(last)?.contains(pane) {
        return None;
    }
    let its_pin = |t: &&Arc<Tab>| {
        Some(t.pin_key()) == origin.pin_key.as_deref() && n.s.in_pinned_container(t.id.as_str())
    };
    let merged = || in_window(&n.s, window).into_iter().find(its_pin);
    let left = n.s.tabs.get(pane).or_else(merged);
    left.filter(|t| t.url == HOME && t.window_id == *window)
}

const GOALS: &[Witness] = &[
    ("pinned again while its old copy is a pane", |_, n| {
        pinned_again(&n.s)
    }),
    ("pinned again, both panes asleep", |_, n| {
        let split = n.s.splits.values().next();
        pinned_again(&n.s)
            && split.is_some_and(|v| v.tab_ids().iter().all(|p| !n.s.tabs[p].page.has_page()))
    }),
    ("pinned again on the page its old copy shows", |_, n| {
        let views = n.s.splits.values();
        let mut panes = views.flat_map(|v| v.origins.keys());
        pinned_again(&n.s) && panes.any(|pane| n.s.tabs[pane].url == NEXT)
    }),
    ("the pane is a regular tab after the close", |m, n| {
        let relaunched = n.trace.iter().any(|step| matches!(**step, Step::Reload));
        let regular = |t: &Arc<Tab>| !n.s.in_pinned_container(t.id.as_str());
        !relaunched && pane_left_by_a_close(m, n).is_some_and(regular)
    }),
    ("the pane is pinned after the close", |m, n| {
        pane_left_by_a_close(m, n).is_some_and(|t| n.s.in_pinned_container(t.id.as_str()))
    }),
];

#[test]
fn split_pane_from_a_pinned_tab() {
    let seed = pinned_tab_dragged_into_a_split(false);
    explore_with_relaunches("split pane, pinned tab", seed, moves, GOALS, Some(5));
}

#[test]
fn split_pane_from_a_pinned_folder() {
    let seed = pinned_tab_dragged_into_a_split(true);
    explore_with_relaunches("split pane, pinned folder", seed, moves, GOALS, Some(5));
}
