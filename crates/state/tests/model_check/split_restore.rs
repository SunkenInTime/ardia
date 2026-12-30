use super::*;

const GUEST: &str = "https://guest.test/";

#[test]
fn closing_and_reopening_a_window_keeps_the_panes_original_home() {
    for folder in [false, true] {
        for pinned_anchor in [false, true] {
            let mut w = seed(1);
            let window = w.state.window_order[0].clone();
            let anchor = w.active(&window);
            let guest = w.open_tab(&window, GUEST);
            if pinned_anchor {
                w.set_pin(&anchor, Some(TabPin::Row));
            }
            if folder {
                w.act(group(std::slice::from_ref(&guest), true));
            } else if !pinned_anchor {
                w.set_pin(&guest, Some(TabPin::Row));
            }
            w.act(split(&[anchor, guest.clone()]));
            let view = w.state.split_of(guest.as_str()).unwrap();
            assert!(view.origins.contains_key(&guest));
            w.act(Action::CloseWindow { window });
            w.state = reload(&w.state);
            w.act(Action::OpenLastWindowOrNew);
            let split = w.state.splits.values().next().unwrap().id.clone();
            w.act(Action::Unsplit { split });
            check_invariants(&w.state);
            let tab = w.state.tabs.values().find(|t| t.url == GUEST).unwrap();
            assert_eq!(tab.pin, (!folder && !pinned_anchor).then_some(TabPin::Row));
            assert_eq!(
                w.state
                    .group_of(tab.id.as_str())
                    .map(|g| (g.name.as_str(), g.pinned)),
                folder.then_some(("G", true))
            );
            if folder || !pinned_anchor {
                assert_eq!(tab.pin_key(), guest.as_str());
            }
        }
    }
}

fn choices(s: &BrowserState) -> Vec<Action> {
    let mut actions = Vec::new();
    if let Some(entry) = s.closed.windows.last() {
        actions.push(Action::RestoreClosed {
            id: entry.id.clone(),
            window: None,
        });
    }
    if let Some(entry) = s.closed.tabs.last() {
        actions.push(Action::RestoreClosed {
            id: entry.id.clone(),
            window: None,
        });
    }
    let Some(anchor) = s.tabs.values().find(|t| t.url == "https://a.test/") else {
        return actions;
    };
    let id = &anchor.id;
    actions.push(close(id, false));
    if s.windows.len() == 1 {
        actions.push(Action::TearOffTabs {
            tabs: vec![id.clone()],
            frame: None,
        });
    } else {
        let other = s
            .window_order
            .iter()
            .find(|w| **w != anchor.window_id)
            .unwrap();
        actions.push(Action::MoveTab {
            tab: id.clone(),
            window: other.clone(),
            index: usize::MAX,
        });
    }
    let Some(guest) = s
        .tabs
        .values()
        .find(|t| t.url == GUEST && t.window_id == anchor.window_id)
    else {
        return actions;
    };
    if let Some(view) = s.split_of(id.as_str()) {
        actions.push(Action::CloseWindow {
            window: anchor.window_id.clone(),
        });
        actions.push(Action::Unsplit {
            split: view.id.clone(),
        });
        actions.push(Action::RemoveFromSplit {
            tab: guest.id.clone(),
        });
    } else {
        actions.push(split(&[id.clone(), guest.id.clone()]));
        if s.group_of(guest.id.as_str()).is_none() {
            actions.push(pin(&guest.id, guest.pin.is_none().then_some(TabPin::Row)));
            actions.push(group(std::slice::from_ref(&guest.id), true));
        }
    }
    actions
}

#[derive(Clone, Debug, PartialEq)]
struct Home {
    pin: Option<TabPin>,
    folder: Option<(String, bool)>,
    pinned_url: Option<String>,
}

fn home(s: &BrowserState, guest: &TabId) -> Home {
    let tab = &s.tabs[guest];
    Home {
        pin: tab.pin.clone(),
        folder: s
            .group_of(guest.as_str())
            .map(|g| (g.name.clone(), g.pinned)),
        pinned_url: tab.pinned_url.clone(),
    }
}

fn walk(s: &BrowserState, expected: Option<&Home>, trace: &mut Vec<Action>) -> usize {
    check_invariants(s);
    let mut visits = 1;
    if trace.len() == 7 {
        return visits;
    }
    for action in choices(s) {
        let mut next = s.clone();
        let mut original = expected.cloned();
        if let Action::SplitTabs { tabs, .. } = &action {
            original = Some(home(s, &tabs[1]));
        }
        let ids = IdGen::with_launch(format!("step{}", trace.len()));
        trace.push(action.clone());
        next.apply(action, T0 + trace.len() as i64 * 1000, &ids)
            .unwrap_or_else(|e| panic!("{trace:?}: {e}"));
        if let Some(want) = &original {
            if !next.closed.windows.is_empty() {
                next = reload(&next);
            } else if next.splits.is_empty() {
                let view = s
                    .splits
                    .values()
                    .next()
                    .unwrap_or_else(|| panic!("missing split: {trace:?}"));
                let window = &view.window_id;
                let guest = next
                    .tabs
                    .values()
                    .find(|t| t.url == GUEST && &t.window_id == window)
                    .unwrap_or_else(|| panic!("{trace:?}"));
                assert_eq!(&home(&next, &guest.id), want, "{trace:?}");
                original = None;
            } else {
                let view = next.splits.values().next().unwrap();
                let guest = view
                    .tab_ids()
                    .into_iter()
                    .find(|id| next.tabs[id].url == GUEST)
                    .unwrap();
                assert!(view.origins.contains_key(&guest), "{trace:?}");
            }
        }
        visits += walk(&next, original.as_ref(), trace);
        trace.pop();
    }
    visits
}

#[test]
fn every_split_restore_interleaving_keeps_the_surviving_panes_home() {
    let mut w = seed(1);
    let window = w.state.window_order[0].clone();
    w.open_tab(&window, GUEST);
    let visits = walk(&w.state, None, &mut Vec::new());
    assert_eq!(visits, 8_688);
}

#[test]
fn mirrored_pin_backups_keep_one_split_with_its_folder_origin() {
    let mut w = seed(1);
    let window = w.state.window_order[0].clone();
    let anchor = w.active(&window);
    let guest = w.open_tab(&window, GUEST);
    w.set_pin(&anchor, Some(TabPin::Row));
    w.act(group(std::slice::from_ref(&guest), true));
    w.act(split(&[anchor, guest.clone()]));
    w.open();
    assert_eq!(w.state.splits.len(), 2);
    let profile = w.default_profile();
    let pins = state::persistence::pin_guard::pins_of(&w.state, std::slice::from_ref(&profile));
    let shapes = pins[profile.as_str()].splits.as_ref().unwrap();
    assert_eq!(shapes.len(), 1);
    let view = shapes[0]
        .clone()
        .into_view(state::SplitId::new("backup"), window);
    assert_eq!(view.origins[&guest].groups[0].name, "G");
}

#[test]
fn forgetting_an_earlier_tab_reindexes_the_pane_and_its_neighbors() {
    let mut w = seed(1);
    let window = w.state.window_order[0].clone();
    let profile = w.default_profile();
    let [anchor, _, guest, _] = [
        "https://anchor.test/",
        "https://before.test/",
        GUEST,
        "https://after.test/",
    ]
    .map(|url| w.open_tab(&window, url));
    let order = w.urls(&window);
    w.act(split(&[anchor, guest]));
    w.act(Action::CloseWindow { window });
    assert!(state::closed::forget_deleted_pages(
        &mut w.state,
        &profile,
        &order[..1],
        &|_| false
    ));
    w.state = reload(&w.state);
    let restored = w.act(Action::OpenLastWindowOrNew).window.unwrap();
    let split = w.state.splits.values().next().unwrap().id.clone();
    w.act(Action::Unsplit { split });
    check_invariants(&w.state);
    assert_eq!(w.urls(&restored), order[1..]);
}

#[test]
fn the_pane_rejoins_the_reopened_folder_that_kept_its_other_tab() {
    for pinned_anchor in [false, true] {
        let mut w = seed(1);
        let window = w.state.window_order[0].clone();
        let anchor = w.active(&window);
        if pinned_anchor {
            w.set_pin(&anchor, Some(TabPin::Row));
        }
        let guest = w.open_tab(&window, GUEST);
        let sibling = w.open_tab(&window, "https://sibling.test/");
        w.act(group(&[guest.clone(), sibling], true));
        w.act(split(&[anchor, guest]));
        w.act(Action::CloseWindow { window });
        w.state = reload(&w.state);
        w.act(Action::OpenLastWindowOrNew);
        let split = w.state.splits.values().next().unwrap().id.clone();
        w.act(Action::Unsplit { split });
        check_invariants(&w.state);
        assert_eq!(
            w.state.groups.len(),
            1,
            "{pinned_anchor}: {:?}",
            w.state.groups
        );
        let folder = w.state.groups.values().next().unwrap();
        assert!(folder.pinned);
        assert_eq!(
            folder
                .tab_ids
                .iter()
                .map(|t| w.state.tabs[t].url.as_str())
                .collect::<Vec<_>>(),
            [GUEST, "https://sibling.test/"]
        );
    }
}
