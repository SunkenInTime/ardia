use super::common::reloaded;
use super::*;
use ardia_state::closed::ClosedTab;
use ardia_state::model::PageKind;
use ardia_state::tabs::Tab;
use ardia_state::{PageUpdate, WindowId};

const HOME: &str = "https://pin.test/";
const PAGES: [&str; 2] = ["https://pin.test/one", "https://pin.test/two"];

fn pin_of<'a>(s: &'a BrowserState, entry: &ClosedTab) -> Option<&'a Arc<Tab>> {
    let tab = s.tabs.get(entry.tab_id.as_ref()?)?;
    (entry.pinned_tile && tab.pin.is_some()).then_some(tab)
}

fn history_key(entry: &ClosedTab) -> Option<&str> {
    entry
        .restore_from
        .as_deref()
        .or(entry.tab_id.as_ref().map(TabId::as_str))
}

fn same_page(entry: &ClosedTab, pin: &Tab, s: &BrowserState) -> bool {
    entry.tab.url == pin.url && pin_of(s, entry).is_some_and(|t| t.pin_key() == pin.pin_key())
}

fn loaded_somewhere(s: &BrowserState, pin: &Tab) -> bool {
    s.tabs
        .values()
        .any(|t| t.pin_key() == pin.pin_key() && t.page.has_page())
}

fn assert_entries_kept(before: &BrowserState, after: &BrowserState) {
    let older = before.closed.tabs.iter();
    for old in older.filter(|e| !e.tab.profile_id.is_incognito()) {
        let kept = after.closed.tabs.iter().find(|e| e.id == old.id);
        assert_eq!(
            kept.map(|e| (&e.tab.url, &e.tab_id, &e.restore_from)),
            Some((&old.tab.url, &old.tab_id, &old.restore_from)),
            "an older entry changed"
        );
    }
}

fn assert_pages_kept(before: &BrowserState, after: &BrowserState) {
    for pin in copies(before)
        .into_iter()
        .filter(|t| t.page.has_page() || !loaded_somewhere(before, t))
    {
        let shown = after
            .tabs
            .values()
            .any(|t| t.pin_key() == pin.pin_key() && t.url == pin.url);
        let listed = after.closed.tabs.iter().any(|e| same_page(e, pin, after));
        assert!(shown || listed, "{} is lost", pin.url);
    }
}

fn assert_replaced_pages_kept(before: &BrowserState, after: &BrowserState) {
    let shows_its_own = |t: &&Arc<Tab>| !matches!(t.page.kind, PageKind::Frozen { .. });
    for pin in copies(before).into_iter().filter(shows_its_own) {
        let open = after.tabs.values().any(|t| t.url == pin.url);
        let listed = after.closed.tabs.iter().any(|e| e.tab.url == pin.url);
        assert!(open || listed || pin.url == HOME, "{} is lost", pin.url);
    }
}

fn assert_new_entries(before: &BrowserState, after: &BrowserState) {
    let added: Vec<&ClosedTab> = after
        .closed
        .tabs
        .iter()
        .filter(|e| before.closed.tabs.iter().all(|old| old.id != e.id))
        .filter(|e| pin_of(before, e).is_some())
        .collect();
    for (i, entry) in added.iter().enumerate() {
        let copies: Vec<&Arc<Tab>> = before
            .tabs
            .values()
            .filter(|t| same_page(entry, t, before))
            .collect();
        let pin = pin_of(before, entry).unwrap();
        assert!(
            added[i + 1..].iter().all(|e| !same_page(e, pin, before)),
            "one close listed {} twice",
            pin.url
        );
        let source = copies.iter().find(|t| t.page.has_page()).unwrap_or(&pin);
        assert_eq!(entry.tab_id.as_ref(), Some(&source.id));
        assert_eq!(
            history_key(entry),
            Some(source.history_key().as_str()),
            "wrong history"
        );
    }
}

fn assert_restored(before: &BrowserState, after: &BrowserState) {
    for entry in &before.closed.tabs {
        if after.closed.tabs.iter().any(|e| e.id == entry.id) {
            continue;
        }
        let Some(pin) = pin_of(before, entry).filter(|t| !loaded_somewhere(before, t)) else {
            continue;
        };
        let restored = &after.tabs[&pin.id];
        assert_eq!(restored.url, entry.tab.url);
        assert_eq!(restored.page.pending_restore(), history_key(entry));
    }
}

pub(super) fn check(before: &BrowserState, step: &Step, after: &BrowserState) {
    match step {
        Step::Reload => {
            assert_entries_kept(before, after);
            assert_pages_kept(before, after);
        }
        Step::Apply(action) => match action.as_ref() {
            Action::CloseTabs { .. } | Action::SleepTabs { .. } | Action::ActivateTab { .. } => {
                assert_entries_kept(before, after);
                assert_pages_kept(before, after);
                assert_new_entries(before, after);
                if !matches!(action.as_ref(), Action::SleepTabs { .. }) {
                    assert_replaced_pages_kept(before, after);
                }
            }
            Action::ReopenClosed { .. } | Action::RestoreClosed { .. } => {
                assert_restored(before, after);
            }
            _ => {}
        },
    }
}

fn copies(s: &BrowserState) -> Vec<&Arc<Tab>> {
    s.tabs.values().filter(|t| t.pin.is_some()).collect()
}

fn close_all(tabs: Vec<TabId>) -> Action {
    Action::CloseTabs {
        tabs,
        last_closes_window: false,
    }
}

fn go_to(tab: &TabId, url: &str) -> Action {
    Action::UpdatePage {
        tab: tab.clone(),
        update: PageUpdate {
            url: Some(url.into()),
            ..PageUpdate::default()
        },
    }
}

fn moves(s: &BrowserState, a: &mut Vec<Action>) {
    let pins = copies(s);
    for pin in &pins {
        a.push(Action::ActivateTab {
            tab: pin.id.clone(),
        });
        a.push(close(&pin.id, false));
        if pin.page.has_page() {
            a.push(Action::SleepTabs {
                tabs: vec![pin.id.clone()],
            });
        }
        if s.windows[&pin.window_id]
            .active_tab_ids
            .get(&pin.profile_id)
            == Some(&pin.id)
        {
            a.extend(PAGES.map(|url| go_to(&pin.id, url)));
        }
    }
    a.push(close_all(pins.iter().map(|t| t.id.clone()).collect()));
    a.push(close_all(pins.iter().rev().map(|t| t.id.clone()).collect()));
    let window: Option<WindowId> = s.window_order.first().cloned();
    for entry in [s.closed.tabs.first(), s.closed.tabs.last()]
        .into_iter()
        .flatten()
    {
        a.push(Action::RestoreClosed {
            id: entry.id.clone(),
            window: window.clone(),
        });
    }
    if !s.closed.tabs.is_empty() {
        a.push(Action::ReopenClosed { window });
    }
}

fn pinned_in_two_windows() -> World {
    let mut w = World::new();
    w.set_setting("pinnedTabsReopenAtPinnedUrl", false);
    let earlier = w.act(open(WindowKind::Main)).window.unwrap();
    let tile = w.open_tab(&earlier, HOME);
    w.set_pin(&tile, Some(TabPin::TILE));
    w.act(go_to(&tile, PAGES[0]));
    w.act(Action::CloseWindow { window: earlier });
    let first = w.act(open(WindowKind::Main)).window.unwrap();
    w.set_setting("pinnedTabsReopenAtPinnedUrl", true);
    let second = w.act(open(WindowKind::Main)).window.unwrap();
    let shown = copies(&w.state)
        .into_iter()
        .find(|t| t.window_id == second)
        .unwrap()
        .id
        .clone();
    w.act(Action::ActivateTab { tab: shown });
    for window in [&first, &second] {
        w.open_tab(window, "https://front.test/");
    }
    w.state = reloaded(&w.state, w.now);
    w
}

fn applied(n: &Node, wanted: fn(&Action) -> bool) -> usize {
    n.trace
        .iter()
        .filter(|step| matches!(step.as_ref(), Step::Apply(a) if wanted(a)))
        .count()
}

#[test]
fn closed_pins() {
    explore_with_relaunches(
        "closed pins",
        pinned_in_two_windows(),
        moves,
        &[
            ("listed twice", |_, n| n.s.closed.tabs.len() >= 2),
            ("history under an earlier tab's key", |_, n| {
                n.s.closed.tabs.iter().any(|e| {
                    let key = e.restore_from.as_deref();
                    key.is_some_and(|key| !n.s.tabs.contains_key(key))
                })
            }),
            ("asleep and loaded copies", |_, n| {
                let pins = copies(&n.s);
                pins.iter().any(|t| t.page.has_page()) && pins.iter().any(|t| !t.page.has_page())
            }),
            ("closed, relaunched, reopened", |_, n| {
                n.trace.iter().any(|step| **step == Step::Reload)
                    && applied(n, |a| matches!(a, Action::CloseTabs { .. })) > 0
                    && applied(n, |a| matches!(a, Action::RestoreClosed { .. })) > 0
            }),
        ],
        Some(6),
    );
}
