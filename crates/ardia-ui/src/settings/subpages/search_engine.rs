use ardia_state::ProfileId;
use ardia_state::omnibox::engines::{ExtensionSearchEngine, SearchEngine};

use crate::settings::SettingsWindowView;
use crate::settings::panes::selected_profile;
use crate::settings::rows::{Row, System};

pub fn search_profile(view: &SettingsWindowView) -> ProfileId {
    selected_profile(view).unwrap_or_else(|| view.state.last_active_profile())
}

pub fn offered_engines(view: &SettingsWindowView) -> Vec<SearchEngine> {
    view.state.search_engines(&search_profile(view))
}

pub fn choice_locked(view: &SettingsWindowView) -> bool {
    controlling_extension(view).is_some()
}

pub fn default_engine(view: &SettingsWindowView) -> SearchEngine {
    view.state.default_search_engine(&search_profile(view))
}

pub fn controlling_extension(view: &SettingsWindowView) -> Option<&ExtensionSearchEngine> {
    view.state
        .controlling_search_extension(&search_profile(view))
}

impl SettingsWindowView {
    pub(crate) fn rows_system(&self) -> System {
        System {
            search_controlled: Some(choice_locked(self)),
            ..self.system
        }
    }

    pub(crate) fn shows_row(&self, row: &Row) -> bool {
        row.shown_in(&self.state.settings, &self.rows_system())
    }
}
