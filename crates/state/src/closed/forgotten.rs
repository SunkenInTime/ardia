use super::{ClosedGroup, ClosedTab, ClosedWindow};
use crate::history::{History, page_key, same_entry};
use crate::ids::ProfileId;
use crate::model::Millis;
use crate::state::BrowserState;
use crate::tabs::TabSnapshot;
use std::collections::HashSet;
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
pub enum Removed<'a> {
    Pages(&'a [String]),
    Visited {
        since: Option<Millis>,
        until: Millis,
        before: Option<&'a History>,
    },
}

impl ClosedGroup {
    fn keeping(&self, keep: impl Fn(&TabSnapshot) -> bool) -> Option<ClosedGroup> {
        let kept: Vec<usize> = (0..self.tabs.len())
            .filter(|i| keep(&self.tabs[*i]))
            .collect();
        if kept.len() == self.tabs.len() {
            return Some(self.clone());
        }
        if kept.iter().all(|i| self.tabs[*i].url.is_empty()) {
            return None;
        }
        let mut group = self.clone();
        group.tabs = picked(&self.tabs, &kept);
        group.tab_ids = self.tab_ids.as_ref().map(|ids| picked(ids, &kept));
        group.closed_tab_ids = picked(&self.closed_tab_ids, &kept);
        for nested in &mut group.nested {
            nested.tab_indexes = moved(&nested.tab_indexes, &kept);
        }
        group.nested.retain(|nested| !nested.tab_indexes.is_empty());
        Some(group)
    }
}

fn picked<T: Clone>(all: &[T], kept: &[usize]) -> Vec<T> {
    kept.iter().filter_map(|i| all.get(*i).cloned()).collect()
}

pub(super) fn moved(indexes: &[usize], kept: &[usize]) -> Vec<usize> {
    indexes
        .iter()
        .filter_map(|old| kept.iter().position(|k| k == old))
        .collect()
}

pub fn forget_deleted_pages(
    state: &mut BrowserState,
    profile: &ProfileId,
    urls: &[String],
    open_tabs_sync: &dyn Fn(&ProfileId) -> bool,
) -> bool {
    if urls.is_empty() {
        return false;
    }
    let closed = forget_removed_pages(state, profile, Removed::Pages(urls), open_tabs_sync);
    let redirects =
        state.edit_typed_redirects(profile, |list, engine| list.remove_urls(engine, urls));
    closed || redirects
}

pub fn forget_removed_pages(
    state: &mut BrowserState,
    profile: &ProfileId,
    removed: Removed<'_>,
    open_tabs_sync: &dyn Fn(&ProfileId) -> bool,
) -> bool {
    let engine = state.engine_profile(profile);
    let history: Option<&History> = state.history.get(&engine).map(|h| &**h);
    let pages: HashSet<_> = match removed {
        Removed::Pages(urls) => urls.iter().map(|url| page_key(url)).collect(),
        Removed::Visited { .. } => HashSet::new(),
    };
    let gone = |tab: &TabSnapshot, closed_at: Millis| {
        let named = match removed {
            Removed::Pages(_) => pages.contains(&page_key(&tab.url)),
            Removed::Visited { since: None, .. } => true,
            Removed::Visited {
                since: Some(since),
                until,
                before,
            } => [before, history]
                .into_iter()
                .flatten()
                .find_map(|h| h.get(&tab.url))
                .map_or_else(
                    || tab.last_active_at.unwrap_or(closed_at) >= since,
                    |page| (since..=until).contains(&page.last_visit),
                ),
        };
        named && state.engine_profile(&tab.profile_id) == engine
    };
    let affected = {
        let parked = state.persisted.parked_pins.values();
        let undo = state.cleared.values();
        state
            .closed
            .snapshots()
            .chain(parked.flat_map(|park| park.tabs.iter().map(|pin| &pin.snapshot)))
            .chain(undo.flat_map(|undo| undo.entries.iter().map(|c| &c.tab)))
            .any(|tab| gone(tab, Millis::MAX))
    };
    if !affected {
        return false;
    }
    let syncs = |c: &ClosedTab| {
        state
            .profiles
            .get(&c.tab.profile_id)
            .is_some_and(|p| p.sync_tabs && open_tabs_sync(&c.tab.profile_id))
    };
    let pins_wait = |w: &ClosedWindow| {
        w.last_window
            && w.window
                .profile_id
                .as_ref()
                .is_some_and(|p| state.persisted.parked_pins.contains_key(p))
    };
    let kept_window = |w: &ClosedWindow| {
        if w.tabs.is_empty() {
            return Some(w.clone());
        }
        w.keeping(|tab| !gone(tab, w.closed_at))
            .filter(|left| {
                left.tabs.len() == w.tabs.len()
                    || left.tabs.iter().any(|t| !t.snapshot.url.is_empty())
            })
            .or_else(|| {
                pins_wait(w).then(|| ClosedWindow {
                    tabs: Vec::new(),
                    groups: Vec::new(),
                    splits: None,
                    ..w.clone()
                })
            })
    };
    let mut closed = (*state.closed).clone();
    let mut cleared = (*state.cleared).clone();
    let mut parked = state.persisted.parked_pins.clone();
    let mut pins_moved = false;
    closed.tabs.retain(|c| !gone(&c.tab, c.closed_at));
    closed
        .cleaned_tabs
        .retain(|c| syncs(c) || !gone(&c.tab, c.closed_at));
    for cleaned in closed.private_cleaned.values_mut() {
        cleaned.retain(|c| !gone(&c.tab, c.closed_at));
    }
    closed.windows = closed.windows.iter().filter_map(kept_window).collect();
    for groups in [&mut closed.groups, &mut closed.deleted_groups] {
        let kept = |g: &ClosedGroup| g.keeping(|tab| !gone(tab, g.closed_at));
        *groups = groups.iter().filter_map(kept).collect();
    }
    cleared.retain(|_, undo| !undo.entries.iter().any(|c| gone(&c.tab, c.closed_at)));
    for pin in parked.values_mut().flat_map(|park| &mut park.tabs) {
        let Some(home) = pin.snapshot.pinned_url.clone() else {
            continue;
        };
        if same_entry(&home, &pin.snapshot.url) || !gone(&pin.snapshot, Millis::MAX) {
            continue;
        }
        pin.snapshot.url = home;
        let home_gone = gone(&pin.snapshot, Millis::MAX);
        let tab = &mut pin.snapshot;
        let seen = history.and_then(|h| h.get(&tab.url)).filter(|_| !home_gone);
        tab.title = seen.map(|page| page.title.clone()).unwrap_or_default();
        tab.favicon = seen.and_then(|page| page.favicon.clone());
        tab.opening_link = Default::default();
        pin.restore_from = None;
        pins_moved = true;
    }
    let changed = pins_moved
        || cleared.len() != state.cleared.len()
        || closed.snapshots().count() != state.closed.snapshots().count();
    if changed {
        state.closed = Arc::new(closed);
        state.cleared = Arc::new(cleared);
        Arc::make_mut(&mut state.persisted).parked_pins = parked;
    }
    changed
}
