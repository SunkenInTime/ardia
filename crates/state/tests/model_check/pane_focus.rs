use super::*;
use state::engine_demand::{EngineRequirement, TabView};
use state::platform::{Platform, PlatformCapabilities};

fn sleeping_first(n: usize) -> (World, Vec<TabId>) {
    let mut w = seed(n);
    let tabs = w.order(&w.state.window_order[0]);
    w.act(Action::SleepTabs {
        tabs: vec![tabs[0].clone()],
    });
    assert!(w.state.tabs[&tabs[0]].page.is_asleep());
    (w, tabs)
}

fn check_focus(s: &BrowserState, action: &Action) {
    for window in s.windows.values() {
        let active = window.active_tab().unwrap();
        let tab = &s.tabs[active];
        assert!(window.tab_ids.contains(active), "{action:?}");
        assert!(!tab.page.is_asleep(), "{active} asleep after {action:?}");
    }
    check_invariants(s);
}

#[test]
fn tearing_off_a_whole_split_wakes_the_source_tab() {
    let (mut w, tabs) = sleeping_first(3);
    let source = w.state.window_order[0].clone();
    w.act(split(&tabs[1..]));
    let action = Action::TearOffTabs {
        tabs: tabs[1..].to_vec(),
        frame: None,
    };
    w.act(action.clone());
    check_focus(&w.state, &action);
    assert_eq!(w.active(&source), tabs[0]);
    let tab = &w.state.tabs[&tabs[0]];
    assert!(!tab.live.discarded);
    let shown = TabView {
        shown: true,
        ..TabView::default()
    };
    for platform in Platform::ALL {
        let os = PlatformCapabilities::for_os(platform);
        assert_ne!(
            EngineRequirement::of_tab(&w.state, os, tab, shown),
            EngineRequirement::None,
            "{platform:?}"
        );
    }
}

#[test]
fn moving_a_pin_wakes_the_source_tab() {
    let (mut w, tabs) = sleeping_first(2);
    let source = w.state.window_order[0].clone();
    w.act(pin(&tabs[1], Some(TabPin::Row)));
    let action = Action::MoveTab {
        tab: tabs[1].clone(),
        window: w.open(),
        index: 0,
    };
    w.act(action.clone());
    check_focus(&w.state, &action);
    assert_eq!(w.active(&source), tabs[0]);
}

fn walk(s: &BrowserState, remaining: u8) {
    if remaining == 0 || s.windows.len() != 1 || s.tabs.len() != 2 {
        return;
    }
    let w = &s.windows[&s.window_order[0]];
    let mut actions = Vec::new();
    let now = T0 + 10_000 - i64::from(remaining);
    if let Some(view) = s.splits.values().next() {
        let panes = view.tab_ids();
        for sizes in [[0., 1.], [1., f64::NAN], [1., f64::MAX]] {
            let mut next = s.clone();
            let resize = Action::ResizeSplit {
                split: view.id.clone(),
                sizes: sizes.into(),
            };
            let ids = IdGen::with_launch("resize");
            assert!(next.apply(resize, now, &ids).is_err());
            assert_eq!(next.splits, s.splits);
        }
        actions.extend([
            Action::Unsplit {
                split: view.id.clone(),
            },
            Action::SwapPanes {
                a: panes[0].clone(),
                b: panes[1].clone(),
            },
            Action::FocusPane {
                window: w.id.clone(),
                delta: 1,
            },
            Action::ResizeSplit {
                split: view.id.clone(),
                sizes: vec![1., 3.],
            },
        ]);
    } else {
        actions.push(split(&w.tab_ids));
    }
    for tab in &w.tab_ids {
        if s.split_of(tab.as_str()).is_some() {
            actions.push(Action::TearOffTabs {
                tabs: vec![tab.clone()],
                frame: None,
            });
        }
        actions.extend([
            close(tab, false),
            Action::ActivateTab { tab: tab.clone() },
            Action::SleepTabs {
                tabs: vec![tab.clone()],
            },
            pin(tab, s.tabs[tab].pin.is_none().then_some(TabPin::Row)),
        ]);
    }
    for action in actions {
        let mut next = s.clone();
        let ids = IdGen::with_launch(format!("pane{remaining}"));
        next.apply(action.clone(), now, &ids).unwrap();
        check_focus(&next, &action);
        let active = next.windows.get(&w.id).and_then(|win| win.active_tab());
        match &action {
            Action::SplitTabs { .. } => assert_eq!(next.splits.len(), 1),
            Action::SwapPanes { a, b } => {
                assert_eq!(active, w.active_tab());
                assert_eq!(
                    next.split_of(a.as_str()).unwrap().tab_ids(),
                    [b.clone(), a.clone()]
                );
            }
            Action::ResizeSplit { split, .. } => {
                assert_eq!(active, w.active_tab());
                let slots = &next.splits[split].slots;
                assert_eq!([slots[0].size(), slots[1].size()], [0.25, 0.75]);
            }
            Action::FocusPane { .. } => assert_ne!(active, w.active_tab()),
            Action::Unsplit { .. } => assert!(next.splits.is_empty()),
            _ => {}
        }
        walk(&next, remaining - 1);
    }
}

#[test]
fn split_transitions_keep_the_active_page_awake() {
    let (w, _) = sleeping_first(2);
    walk(&w.state, 4);
}
