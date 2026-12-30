use crate::common::{World, check_invariants};
use state::groups::TabGroup;
use state::model::TabPin;
use state::{
    Action, ActionError, BrowserState, BrowserStore, GroupPatch, IdGen, NewTab, TabId, WindowId,
};
use std::sync::Arc;

const APP: &str = "https://app.example/";
const ROW: &str = "https://row.example/";
const A: &str = "https://a.example/";
const B: &str = "https://b.example/";

fn scene() -> World {
    let mut w = World::new();
    let first = w.open();
    for (url, pin) in [(APP, TabPin::TILE), (ROW, TabPin::Row)] {
        let tab = w.open_tab(&first, url);
        w.set_pin(&tab, Some(pin));
    }
    for url in [A, B] {
        let tab = w.open_tab(&first, url);
        w.act(Action::GroupTabs {
            tabs: vec![tab],
            name: url.into(),
            pinned: true,
        });
    }
    let closed = w.open_tab(&first, "https://closed.example/");
    w.close(&[&closed]);
    assert_eq!(w.state.closed.tabs.len(), 1);
    w.open_tab(&first, "https://first.example/");
    let second = w.open();
    w.open_tab(&second, "https://second.example/");
    w
}

fn pins<'a>(s: &'a BrowserState, window: &WindowId) -> Vec<(&'a str, Option<TabPin>)> {
    s.windows[window]
        .tab_ids
        .iter()
        .filter(|id| s.in_pinned_container(id.as_str()))
        .map(|id| {
            let t = &s.tabs[id];
            (t.pinned_url.as_deref().expect("a home"), t.pin.clone())
        })
        .collect()
}

fn find(s: &BrowserState, window: &WindowId, url: &str) -> Option<TabId> {
    s.windows[window]
        .tab_ids
        .iter()
        .find(|id| s.tabs[*id].url == url)
        .cloned()
}

fn folder<'a>(s: &'a BrowserState, window: &WindowId, name: &str) -> &'a TabGroup {
    s.groups
        .values()
        .find(|g| g.window_id == *window && g.name == name)
        .unwrap()
}

fn edits(s: &BrowserState, window: &WindowId, url: &str) -> [(Action, bool, bool); 6] {
    let add = |pin| Action::NewTab {
        window: window.clone(),
        tab: NewTab {
            url: Some(url.into()),
            background: true,
            pin: Some(pin),
            ..Default::default()
        },
    };
    let set = |home, pin| Action::SetPin {
        tab: find(s, window, home).unwrap(),
        pin,
    };
    [
        (add(TabPin::TILE), true, false),
        (set(APP, None), true, false),
        (set(ROW, Some(TabPin::TILE)), true, true),
        (set(APP, Some(TabPin::Row)), true, true),
        (add(TabPin::Row), false, true),
        (set(ROW, None), false, true),
    ]
}

#[test]
fn competing_pin_edits_are_atomic_in_both_window_orders() {
    let w = scene();
    for order in [[0, 1], [1, 0]] {
        let [first, second] = order.map(|i| &w.state.window_order[i]);
        for (one, tiles, rows) in edits(&w.state, first, "https://one.example/") {
            for (two, other_tiles, other_rows) in edits(&w.state, second, "https://two.example/") {
                let now = w.now + 1;
                let ids = IdGen::with_launch("batch");
                let store = BrowserStore::in_memory_with_clock(w.state.clone(), ids, move || now);
                let before = store.snapshot();
                let result = store.dispatch_batch(vec![one.clone(), two.clone()]);
                let after = store.snapshot();
                let unpin = |action: &Action| matches!(action, Action::SetPin { pin: None, .. });
                if tiles && other_tiles && unpin(&one) && unpin(&two) {
                    result.unwrap();
                    for window in [first, second] {
                        assert_eq!(pins(&after, window), pins(&before, window)[1..]);
                    }
                } else if tiles && other_tiles || rows && other_rows {
                    assert!(
                        matches!(result, Err(ActionError::Invalid(_))),
                        "accepted {one:?} and {two:?}, leaving {:?} and {:?}",
                        pins(&after, first),
                        pins(&after, second)
                    );
                    assert!(Arc::ptr_eq(&before, &after));
                } else {
                    result.unwrap();
                    let ids = IdGen::with_launch("serial");
                    let (middle, _) = before.reduce(one.clone(), now, &ids).unwrap();
                    let (serial, _) = middle.reduce(two, now + 1, &ids).unwrap();
                    for window in [first, second] {
                        assert_eq!(pins(&after, window), pins(&serial, window));
                    }
                    check_invariants(&after);
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Placement {
    First,
    Last,
    Nested,
}

#[derive(Clone, Debug)]
enum Step {
    Set(Option<TabPin>),
    Move(Placement),
    Fold,
    Close,
    Reopen,
}

fn closed_active(s: &BrowserState) -> &str {
    let tabs = &s.closed.windows[0].tabs;
    &tabs.iter().find(|t| t.active).unwrap().snapshot.url
}

fn walk(w: &World, placement: Placement, row: Option<TabPin>, path: &mut Vec<(usize, Step)>) {
    use Placement::*;
    use Step::*;
    let s = &w.state;
    let mut expected = vec![(APP, Some(TabPin::TILE))];
    if row.is_some() {
        expected.push((ROW, row.clone()));
    }
    let order = if placement == First { [B, A] } else { [A, B] };
    expected.extend(order.map(|url| (url, None)));
    check_invariants(s);
    assert_eq!(s.closed.windows.len() + s.windows.len(), 2, "{path:?}");
    let mut keys = None;
    for window in s.window_order.iter() {
        assert_eq!(pins(s, window), expected, "{path:?}");
        let a = folder(s, window, A);
        let b = folder(s, window, B);
        assert_eq!(
            b.parent_id.as_ref(),
            (placement == Nested).then_some(&a.id),
            "{path:?}"
        );
        let members = if placement == Nested { 2 } else { 1 };
        assert_eq!(a.tab_ids.len(), members, "{path:?}");
        let mut local = vec![a.pin_key(), b.pin_key()];
        for id in &s.windows[window].tab_ids {
            if s.in_pinned_container(id.as_str()) {
                local.push(s.tabs[id].pin_key());
            }
        }
        if let Some(other) = &keys {
            assert_eq!(other, &local, "{path:?}");
        }
        keys = Some(local);
    }
    if path.len() == 3 {
        return;
    }
    for (i, window) in s.window_order.iter().enumerate() {
        let a = folder(s, window, A);
        let b = folder(s, window, B);
        for step in [
            Set(None),
            Set(Some(TabPin::Row)),
            Set(Some(TabPin::TILE)),
            Move(First),
            Move(Last),
            Move(Nested),
            Fold,
            Close,
            Reopen,
        ] {
            let mut next_row = row.clone();
            let mut next_place = placement;
            let action = match &step {
                Set(target) if *target != row => {
                    let Some(tab) = find(s, window, ROW) else {
                        continue;
                    };
                    next_row = target.clone();
                    Action::SetPin {
                        tab,
                        pin: next_row.clone(),
                    }
                }
                Move(to) if *to != placement => {
                    next_place = *to;
                    Action::MoveGroup {
                        group: b.id.clone(),
                        before: (*to == First).then(|| find(s, window, A).unwrap()),
                        pinned: true,
                        parent: (*to == Nested).then(|| a.id.clone()),
                    }
                }
                Fold => Action::UpdateGroup {
                    group: a.id.clone(),
                    patch: GroupPatch {
                        collapsed: Some(!a.collapsed),
                        ..Default::default()
                    },
                },
                Close if s.windows.len() == 2 => Action::CloseWindow {
                    window: window.clone(),
                },
                Reopen if s.windows.len() == 1 => Action::ReopenClosed { window: None },
                _ => continue,
            };
            path.push((i, step));
            let step = &path.last().unwrap().1;
            let mut next = World::from_state(s.clone());
            next.now = w.now;
            next.ids = IdGen::with_launch(format!("walk{}", path.len()));
            let out = next.act(action);
            assert_eq!(next.state.closed.tabs, s.closed.tabs, "{path:?}");
            if matches!(step, Close) {
                assert_eq!(closed_active(&next.state), w.active_url(window), "{path:?}");
            }
            for live in next.state.window_order.iter() {
                if s.windows.contains_key(live) {
                    assert_eq!(next.active(live), w.active(live), "{path:?}");
                    let toggled = matches!(step, Fold) && live == window;
                    assert_eq!(
                        folder(&next.state, live, A).collapsed,
                        folder(s, live, A).collapsed ^ toggled,
                        "{path:?}"
                    );
                }
            }
            if matches!(step, Reopen) {
                assert_eq!(
                    next.active_url(&out.window.unwrap()),
                    closed_active(s),
                    "{path:?}"
                );
            }
            walk(&next, next_place, next_row, path);
            path.pop();
        }
    }
}

#[test]
fn every_three_step_sequence_preserves_pin_homes_order_and_selection() {
    let mut path = Vec::new();
    walk(&scene(), Placement::Last, Some(TabPin::Row), &mut path);
}
