use super::{ClosedGroup, ClosedLists, ClosedTab, ClosedWindow};
use crate::ids::{EntryId, ProfileId, TabId};
use crate::state::BrowserState;
use std::collections::HashSet;

pub type HistoryKeys = Vec<(ProfileId, String)>;

fn of_tab(entry: &ClosedTab) -> impl Iterator<Item = (&ProfileId, &str)> {
    entry
        .restore_from
        .as_deref()
        .into_iter()
        .chain(entry.tab_id.as_ref().map(TabId::as_str))
        .map(|key| (&entry.tab.profile_id, key))
}

fn of_window(entry: &ClosedWindow) -> impl Iterator<Item = (&ProfileId, &str)> {
    entry.tabs.iter().filter_map(|tab| {
        let key = tab.tab_id.as_ref()?.as_str();
        Some((&tab.snapshot.profile_id, key))
    })
}

fn of_group(entry: &ClosedGroup) -> impl Iterator<Item = (&ProfileId, &str)> {
    let saved = entry.tab_ids.iter().flatten().map(String::as_str);
    let own = entry.closed_tab_ids.iter().map(TabId::as_str);
    let profile = entry.tabs.first().map(|tab| &tab.profile_id);
    saved
        .chain(own)
        .filter_map(move |key| Some((profile?, key)))
}

impl ClosedLists {
    fn history_keys(
        &self,
        wanted: impl Fn(&EntryId) -> bool + Copy,
    ) -> impl Iterator<Item = (&ProfileId, &str)> {
        let tabs = self
            .tabs
            .iter()
            .chain(self.all_cleaned())
            .filter(move |entry| wanted(&entry.id))
            .flat_map(of_tab);
        let windows = self
            .windows
            .iter()
            .filter(move |entry| wanted(&entry.id))
            .flat_map(of_window);
        let groups = self
            .groups
            .iter()
            .chain(&self.deleted_groups)
            .filter(move |entry| wanted(&entry.id))
            .flat_map(of_group);
        tabs.chain(windows).chain(groups)
    }
}

pub fn history_keys_of(state: &BrowserState, entries: &HashSet<EntryId>) -> HistoryKeys {
    let mut seen = HashSet::new();
    state
        .closed
        .history_keys(|id| entries.contains(id))
        .filter(|(profile, key)| !profile.is_incognito() && !key.is_empty())
        .filter(|(profile, key)| seen.insert((*profile, *key)))
        .map(|(profile, key)| (profile.clone(), key.to_owned()))
        .collect()
}

pub fn drop_history_keys_in_use(state: &BrowserState, keys: &mut HistoryKeys) {
    let parked = state
        .persisted
        .parked_pins
        .values()
        .flat_map(|park| &park.tabs);
    let used: HashSet<&str> =
        state
            .tabs
            .values()
            .filter_map(|tab| tab.page.pending_restore())
            .chain(state.closed.history_keys(|_| true).map(|(_, key)| key))
            .chain(parked.flat_map(|pin| {
                std::iter::once(pin.id.as_str()).chain(pin.restore_from.as_deref())
            }))
            .collect();
    keys.retain(|(_, key)| !used.contains(key.as_str()));
}
