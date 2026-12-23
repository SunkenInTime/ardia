use super::*;
use crate::pin_share::{holder_of, holder_of_page};

impl Tx<'_> {
    pub(super) fn show_after_close(&mut self, window: &WindowId, next: &TabId) {
        let behind = self.s.focus_order.first() != Some(window);
        let seen_elsewhere = holder_of(self.s, next).is_some_and(|page| {
            let holder = self.s.windows.get(&page.window_id);
            holder.is_some_and(|w| crate::tab_use::shown_in(self.s, w).contains(&page.id))
        });
        if behind && seen_elsewhere {
            self.activate_in_place(next);
        } else {
            self.activate(next);
        }
    }

    pub(in crate::actions) fn page_owner<'a>(&'a self, tab: &'a Tab) -> &'a Tab {
        let holder = holder_of_page(Some(tab)).and_then(|id| self.s.tabs.get(id));
        holder.map_or(tab, |holder| holder)
    }

    pub(super) fn saved_history_of(&self, tab: &Tab) -> Option<String> {
        let page = self.page_owner(tab);
        let shared = (page.id != tab.id).then(|| page.id.to_string());
        let restoring = page.page.pending_restore().map(str::to_owned);
        restoring.or(shared)
    }
}
