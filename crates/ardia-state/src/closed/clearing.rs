use super::{ClosedTab, ClosedWindow, HistoryKeys};
use crate::ids::{EntryId, ProfileId, WindowId};
use crate::model::Millis;
use crate::state::BrowserState;
use crate::windows::{BrowserWindow, WindowKind};
use std::collections::HashSet;

fn cleared_window<'a>(
    state: &'a BrowserState,
    window: Option<&WindowId>,
) -> Option<&'a BrowserWindow> {
    let regular = |kind: WindowKind| kind != WindowKind::LittleArdia && kind.has_tabs();
    let shown = || {
        let order = state.focus_order.iter().chain(state.window_order.iter());
        let mut windows = order.filter_map(|id| state.windows.get(id));
        windows.find(|w| regular(w.kind))
    };
    window
        .and_then(|id| state.windows.get(id))
        .or_else(shown)
        .map(|w| &**w)
        .filter(|w| w.kind != WindowKind::Incognito)
}

pub const RECENTLY_CLOSED_SHOWN: usize = 10;

pub fn recently_closed_to_clear(
    state: &BrowserState,
    window: Option<&WindowId>,
) -> HashSet<EntryId> {
    let mut gone = HashSet::new();
    let Some(w) = cleared_window(state, window) else {
        return gone;
    };
    let listed = |profile: Option<&ProfileId>, closed_in: Option<&WindowId>| {
        state.lists_closed_in(w, profile, closed_in)
    };
    let closed = &state.closed;
    let tabs: Vec<&ClosedTab> = closed
        .tabs
        .iter()
        .filter(|c| {
            !c.tab.profile_id.is_incognito() && listed(Some(&c.tab.profile_id), Some(&c.window_id))
        })
        .collect();
    let windows: Vec<&ClosedWindow> = closed
        .windows
        .iter()
        .filter(|c| listed(c.window.profile_id.as_ref(), None))
        .collect();
    let any_regular_open = state
        .windows
        .values()
        .any(|o| matches!(o.kind, WindowKind::Main | WindowKind::Incognito));
    let reopens_next = closed
        .windows
        .last()
        .filter(|c| c.last_window && !any_regular_open)
        .map(|c| c.id.clone());
    let mut newest: Vec<(Millis, &EntryId)> = tabs
        .iter()
        .map(|c| (c.closed_at, &c.id))
        .chain(windows.iter().map(|c| (c.closed_at, &c.id)))
        .collect();
    newest.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    let shown: HashSet<&EntryId> = newest
        .iter()
        .take(RECENTLY_CLOSED_SHOWN)
        .map(|(_, id)| *id)
        .collect();
    gone.extend(tabs.iter().map(|c| c.id.clone()));
    gone.extend(
        windows
            .iter()
            .filter(|c| reopens_next.as_ref() != Some(&c.id) || shown.contains(&c.id))
            .map(|c| c.id.clone()),
    );
    gone.extend(
        closed
            .groups
            .iter()
            .filter(|g| state.lists_closed_group_in(w, g))
            .map(|g| g.id.clone()),
    );
    gone
}

fn history_keys_of(state: &BrowserState, entries: &HashSet<EntryId>) -> HistoryKeys {
    let mut seen = HashSet::new();
    state
        .closed
        .history_keys(|id| entries.contains(id))
        .filter(|(profile, key)| !profile.is_incognito() && !key.is_empty())
        .filter(|(profile, key)| seen.insert((*profile, *key)))
        .map(|(profile, key)| (profile.clone(), key.to_owned()))
        .collect()
}

pub fn history_keys_to_clear(state: &BrowserState, window: Option<&WindowId>) -> HistoryKeys {
    let mut keys = history_keys_of(state, &recently_closed_to_clear(state, window));
    if let Some(w) = cleared_window(state, window) {
        let left = state.closed.left_histories.iter();
        for row in left.filter(|row| state.lists_closed_in(w, Some(&row.profile_id), None)) {
            let key = (row.profile_id.clone(), row.key.clone());
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    keys
}
