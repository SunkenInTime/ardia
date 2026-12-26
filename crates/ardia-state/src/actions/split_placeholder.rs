use super::*;
use crate::tabs::SplitHalf;

impl Tx<'_> {
    fn copies_of(&self, tab: &TabId) -> Vec<Arc<Tab>> {
        let Some(tab) = self.s.tabs.get(tab) else {
            return Vec::new();
        };
        let tabs = self
            .s
            .tabs
            .values()
            .filter(|t| t.pin_key() == tab.pin_key());
        tabs.filter(|t| t.profile_id == tab.profile_id)
            .cloned()
            .collect()
    }

    pub(super) fn mark_placeholder(&mut self, tab: &TabId, placeholder: bool) {
        for copy in self.copies_of(tab) {
            let half = if placeholder && copy.shows_new_tab() {
                SplitHalf::Placeholder
            } else {
                SplitHalf::Kept
            };
            if copy.live.split_half != half
                && let Some(t) = self.tab_mut(&copy.id)
            {
                t.live.split_half = half;
            }
        }
    }

    pub(super) fn opens_in_placeholder(&mut self, tab: &Tab, url: Option<&str>) {
        if tab.url.is_empty() && url.is_some_and(|url| !url.is_empty()) {
            self.mark_placeholder(&tab.id, false);
        }
    }

    pub(super) fn replace_split(&mut self, split: &SplitId, view: Option<SplitView>) {
        push_unique(&mut self.out.changes.splits, split);
        let view = view.filter(|v| v.pane_count() >= 2);
        let panes = view.as_ref().map(|v| v.tab_ids()).unwrap_or_default();
        let before = match view {
            Some(view) => self.splits_mut().insert(split.clone(), Arc::new(view)),
            None => self.splits_mut().shift_remove(split),
        };
        let before = before.map(|v| v.tab_ids()).unwrap_or_default();
        for left in before.iter().filter(|pane| !panes.contains(pane)) {
            self.mark_placeholder(left, false);
        }
    }

    pub(super) fn placeholder_copies(&self, pane: &TabId) -> Vec<TabId> {
        let copies = self.copies_of(pane);
        let marked = copies
            .iter()
            .any(|t| t.live.split_half == SplitHalf::Placeholder);
        if !marked || !copies.iter().all(|t| never_had_a_page(t)) {
            return Vec::new();
        }
        copies.iter().map(|t| t.id.clone()).collect()
    }

    pub(super) fn split_half_of_copy(&self, src: &Tab) -> SplitHalf {
        let marked = src.live.split_half == SplitHalf::Placeholder;
        if marked && !self.placeholder_copies(&src.id).is_empty() {
            SplitHalf::Placeholder
        } else {
            SplitHalf::Kept
        }
    }

    pub(super) fn drop_into_pane(&mut self, pane: &TabId, tab: &TabId) -> Result<(), ActionError> {
        let copies = self.placeholder_copies(pane);
        self.put_tab_in_pane(pane, tab)?;
        self.close_tabs_recording(&copies, false, false);
        Ok(())
    }
}

fn never_had_a_page(t: &Tab) -> bool {
    let untouched = t.live.navigation.is_none() && t.page.wake.is_none();
    let blank = t.shows_new_tab() && !t.page.has_page() && t.pin_home().is_empty();
    blank && untouched && t.custom_title.is_none()
}
