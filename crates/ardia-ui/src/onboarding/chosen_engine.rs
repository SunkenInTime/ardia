use ardia_state::BrowserState;
use ardia_state::omnibox::engines::SearchEngine;

use super::{OnboardingWindowView, flow};

pub(super) fn engines_in(state: &BrowserState, window: Option<&str>) -> Vec<SearchEngine> {
    let profile = window
        .and_then(|id| state.window(id))
        .map_or_else(|| state.last_active_profile(), |w| w.profile_id.clone());
    state.search_engines(&profile)
}

impl OnboardingWindowView {
    pub(crate) fn chosen_engine(&self, fcx: &flow::Context) -> SearchEngine {
        let chosen = self.flow.resolve_str("searchEngine", fcx);
        let profile = self.profile();
        let controlled = self.extension_controls_search();

        self.state
            .search_engines(&profile)
            .into_iter()
            .find(|e| !controlled && e.id == chosen)
            .unwrap_or_else(|| self.state.default_search_engine(&profile))
    }

    pub(super) fn extension_controls_search(&self) -> bool {
        self.state
            .controlling_search_extension(&self.profile())
            .is_some()
    }
}
