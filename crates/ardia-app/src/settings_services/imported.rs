use std::collections::HashSet;

use ardia_state::ProfileId;
use ardia_state::downloads::engine_profile_of_folder;
use ardia_ui::settings::data::SettingsQuery;

use super::AppCoordinator;

impl AppCoordinator {
    pub(crate) fn refetch_saved_data(
        &self,
        profile: &ProfileId,
        wanted: fn(&SettingsQuery) -> bool,
    ) {
        let state = self.store.snapshot();
        let engine = state.engine_profile(profile);
        let shares_engine = |other: &ProfileId| {
            engine_profile_of_folder(&state.engine_profile(other))
                == engine_profile_of_folder(&engine)
        };
        let known: HashSet<SettingsQuery> = {
            let bridge = self.bridge.lock();
            let services = &bridge.settings_services;
            services
                .values
                .keys()
                .chain(services.asked.iter())
                .filter(|query| wanted(query) && query.profile().is_some_and(shares_engine))
                .cloned()
                .collect()
        };
        self.refetch_settings_queries(known);
    }
}
