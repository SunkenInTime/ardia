use super::own_pages::{SharedPage, pages_of};
use super::*;
use crate::tabs::{is_blank_address, is_new_tab_url};

fn families_leaving_splits(s: &BrowserState, prev: &BrowserState) -> HashSet<String> {
    let panes = prev.splits.values().flat_map(|v| v.tab_ids());
    panes
        .filter(|id| !prev.in_pinned_container(id.as_str()))
        .filter(|id| s.split_of(id.as_str()).is_none() || s.in_pinned_container(id.as_str()))
        .filter_map(|id| s.tabs.get(&id))
        .map(|t| family_key(t))
        .collect()
}

fn is_page(tab: &Tab) -> bool {
    !is_blank_address(&tab.url) && !is_new_tab_url(&tab.url)
}

fn is_listed_on_another_page(s: &BrowserState, half: &Tab) -> bool {
    s.tabs.values().any(|t| {
        t.id != half.id
            && t.profile_id == half.profile_id
            && t.pin_key() == half.pin_key()
            && s.split_of(t.id.as_str()).is_none()
            && is_page(t)
            && !same_address(&t.url, &half.url)
    })
}

impl Tx<'_> {
    pub(in crate::actions) fn part_split_half(&mut self, id: &TabId) {
        if !shares_tabs(self.s)
            || self.s.split_of(id.as_str()).is_none()
            || self.s.in_pinned_container(id.as_str())
        {
            return;
        }
        let half = self.s.tabs.get(id);
        if half.is_some_and(|half| is_listed_on_another_page(self.s, half)) {
            self.with_own_keys(std::slice::from_ref(id));
        }
    }

    pub(in crate::actions) fn part_pages_of_ended_splits(&mut self, prev: &BrowserState) {
        if !shares_tabs(self.s) || !shares_tabs(prev) || prev.splits.is_empty() {
            return;
        }
        let leaving = families_leaving_splits(self.s, prev);
        if leaving.is_empty() {
            return;
        }
        let mut families: IndexMap<String, Vec<Arc<Tab>>> = IndexMap::new();
        for tab in self.s.tabs.values() {
            let id = tab.id.as_str();
            let stays_in_split = self.s.split_of(id).is_some() && !self.s.in_pinned_container(id);
            let key = family_key(tab);
            if leaving.contains(&key)
                && !stays_in_split
                && !prev.in_pinned_container(id)
                && !tab.live.peek
                && is_page(tab)
                && is_regular(self.s.windows.get(&tab.window_id))
            {
                families.entry(key).or_default().push(Arc::clone(tab));
            }
        }
        let panes: HashSet<TabId> = prev.splits.values().flat_map(|v| v.tab_ids()).collect();
        let is_listed = |page: &SharedPage| {
            let mut tabs = std::iter::once(&page.shown).chain(&page.copies);
            tabs.any(|t| !panes.contains(&t.id))
        };
        for family in families.into_values() {
            let mut pages = pages_of(family, |_| 0, |_| false);
            let keeps_key = pages.iter().position(is_listed).unwrap_or(0);
            let kept = pages.remove(keeps_key);
            for page in &pages {
                if !same_address(&page.shown.url, &kept.shown.url) {
                    self.part_from_family(page);
                }
            }
        }
    }
}
