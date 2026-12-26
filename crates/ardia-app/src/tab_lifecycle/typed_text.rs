use ardia_engine::EngineError;
use ardia_state::TabId;
use ardia_state::pin_share::live_page_of;

use super::engine_codes::{may_hold_typed_text, page_went_unchecked};
use super::is_awake_engine_tab;
use crate::coordinator::AppCoordinator;

const LONGER_THAN_ANY_TAB_IS_HIDDEN_SECONDS: f64 = 10.0 * 365.0 * 24.0 * 60.0 * 60.0;

impl AppCoordinator {
    pub(crate) fn without_typed_text(&self, mut tabs: Vec<TabId>) -> Vec<TabId> {
        let state = self.store().snapshot();
        tabs.retain(|tab| self.webkit_page_holds(&live_page_of(&state, tab)).is_none());
        let Some(engine) = self.engine().filter(|engine| engine.is_started()) else {
            return tabs;
        };
        tabs.retain(|tab| {
            let page = live_page_of(&state, tab);
            let engine_tab = {
                let bridge = self.bridge.lock();
                let Some(id) = bridge.tabs.by_left(&page) else {
                    return true;
                };
                if !is_awake_engine_tab(&bridge, &state, &page) {
                    return true;
                }
                *id
            };
            let answer = engine.sleep_if_hidden(engine_tab, LONGER_THAN_ANY_TAB_IS_HIDDEN_SECONDS);
            let safe = match answer {
                Ok(kept_by) if may_hold_typed_text(&kept_by) => Ok(false),
                Ok(kept_by) if page_went_unchecked(&kept_by) => {
                    engine.tab_info(engine_tab).map(|info| info.discarded)
                }
                answer => answer.map(|_| true),
            };
            match safe {
                Ok(safe) => safe,
                Err(EngineError::UnknownTab(_)) => true,
                Err(problem) => {
                    log::debug!("{tab} isn't cleaned up, its page couldn't be checked: {problem}");
                    false
                }
            }
        });
        tabs
    }
}
