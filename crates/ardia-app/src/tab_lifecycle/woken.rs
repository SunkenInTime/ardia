use ardia_state::TabId;
use ardia_state::actions::{Action, PageUpdate};
use ardia_state::pin_share::holder_of_page;

use crate::coordinator::AppCoordinator;

impl AppCoordinator {
    pub(crate) fn mark_woken_page(&self, tab: &TabId) {
        let state = self.store().snapshot();
        let Some(listed) = state.tab(tab.as_str()) else {
            return;
        };
        let known = listed.page.has_page();
        if listed.url.is_empty()
            || holder_of_page(Some(listed)).is_some()
            || (known && !listed.live.discarded)
        {
            return;
        }
        let sleeps_again = self
            .engine_tab(tab)
            .and_then(|page| self.engine()?.tab_info(page).ok())
            .is_some_and(|info| info.discarded);
        if sleeps_again {
            return;
        }
        if !known {
            return self.mark_page_awake(listed);
        }
        self.dispatch_quietly(Action::UpdatePage {
            tab: tab.clone(),
            update: PageUpdate {
                discarded: Some(false),
                ..PageUpdate::default()
            },
        });
        self.mark_dirty();
    }
}
