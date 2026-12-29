use super::*;
use crate::closed::{HistoryKeys, drop_history_keys_in_use};

fn may_have_a_history(tab: &Tab) -> bool {
    let opened = tab.page.wake.is_some() || tab.last_active_at > tab.created_at;
    !tab.url.is_empty() && (opened || tab.page.has_page())
}

pub(super) fn has_only_left_histories(tab: &Tab) -> bool {
    tab.went_home_at.is_some() && tab.page.pending_restore().is_none()
}

impl Tx<'_> {
    pub(super) fn pins_with_a_history(
        &self,
        window: &BrowserWindow,
        left: &[Arc<Tab>],
    ) -> Vec<Arc<Tab>> {
        if window.kind != WindowKind::Main {
            return Vec::new();
        }
        let tabs = window.tab_ids.iter().filter_map(|id| self.s.tabs.get(id));
        tabs.filter(|tab| self.s.in_pinned_container(tab.id.as_str()))
            .chain(left)
            .filter(|tab| !tab.profile_id.is_incognito() && may_have_a_history(tab))
            .cloned()
            .collect()
    }

    pub(super) fn keep_left_histories(&mut self, closed: &[Arc<Tab>]) {
        let mut keys: HistoryKeys = closed
            .iter()
            .map(|tab| (tab.profile_id.clone(), tab.history_key().to_string()))
            .filter(|(_, key)| !self.s.tabs.contains_key(key.as_str()))
            .collect();
        if keys.is_empty() {
            return;
        }
        drop_history_keys_in_use(self.s, &mut keys);
        if !keys.is_empty() {
            self.closed_mut().push_left_histories(keys, false);
        }
    }
}
