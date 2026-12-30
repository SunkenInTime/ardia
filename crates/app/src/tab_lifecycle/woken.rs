use engine::{EngineEvent, EngineTabId};
use state::TabId;
use state::actions::{Action, PageUpdate};
use state::pin_share::holder_of_page;

use crate::coordinator::AppCoordinator;

impl AppCoordinator {
    pub(crate) fn on_discarded_changed(
        &self,
        page: EngineTabId,
        discarded: bool,
        reason: Option<&str>,
    ) {
        let Some(tab) = self.state_tab(page) else {
            return;
        };
        if let Some(info) = self.engine().and_then(|engine| engine.tab_info(page).ok()) {
            if info.closed {
                return;
            }
            if discarded != info.discarded {
                if discarded
                    && self.event_in_flight(&EngineEvent::DiscardedChanged {
                        tab: page,
                        discarded: false,
                        reason: None,
                    })
                {
                    self.suspend_media_for_discard(&tab);
                }
                return;
            }
        }
        if !discarded {
            self.resume_media_after_discard(&tab);
            return;
        }
        if reason == Some("proactive")
            && self
                .store()
                .snapshot()
                .tab(tab.as_str())
                .is_some_and(|listed| listed.is_pinned())
        {
            telemetry::counts::count("pinned_tabs_slept_by_memory_saver");
        }
        self.mark_slept(&tab);
    }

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
