use ardia_state::omnibox::engines::SearchEngine;

use super::{OnboardingWindowView, flow};

impl OnboardingWindowView {
    pub(crate) fn chosen_engine(&self, fcx: &flow::Context) -> SearchEngine {
        let chosen = self.flow.resolve_str("searchEngine", fcx);
        let profile = self.profile();
        let controlled = self.state.controlling_search_extension(&profile).is_some();

        self.state
            .search_engines(&profile)
            .into_iter()
            .find(|e| !controlled && e.id == chosen)
            .unwrap_or_else(|| self.state.default_search_engine(&profile))
    }
}
