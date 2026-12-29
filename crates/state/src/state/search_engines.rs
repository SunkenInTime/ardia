use crate::ids::ProfileId;
use crate::omnibox::engines::{
    ExtensionSearchEngine, SearchEngine, all_engines, engine_by_id, extension_engine_id,
    is_extension_engine_id,
};

use super::BrowserState;

impl BrowserState {
    pub fn extension_search_engines(&self, profile: &ProfileId) -> Vec<ExtensionSearchEngine> {
        let owner = profile.suggestion_source();
        self.settings
            .extension_search_engines
            .iter()
            .filter(|e| e.profile == owner.as_str())
            .cloned()
            .collect()
    }

    pub fn controlling_search_extension(
        &self,
        profile: &ProfileId,
    ) -> Option<&ExtensionSearchEngine> {
        let owner = profile.suggestion_source();
        self.settings
            .extension_search_engines
            .iter()
            .find(|e| e.is_default && e.profile == owner.as_str())
    }

    pub fn search_engines(&self, profile: &ProfileId) -> Vec<SearchEngine> {
        all_engines(
            &self.settings.custom_search_engines,
            &self.extension_search_engines(profile),
            &self.settings.custom_search_url,
        )
    }

    pub fn default_search_engine(&self, profile: &ProfileId) -> SearchEngine {
        let engines = self.search_engines(profile);
        let controlling = self
            .controlling_search_extension(profile)
            .map(|e| extension_engine_id(&e.extension_id));
        match controlling {
            Some(id) => engine_by_id(&engines, &id),
            None => self.chosen_search_engine(&engines),
        }
    }

    pub fn chosen_search_engine(&self, engines: &[SearchEngine]) -> SearchEngine {
        let saved = &self.settings.search_engine;
        let missing = is_extension_engine_id(saved) && !engines.iter().any(|e| &e.id == saved);
        let chosen = self
            .settings_meta
            .engine_before_extension
            .as_ref()
            .filter(|_| missing)
            .unwrap_or(saved);

        engine_by_id(engines, chosen)
    }
}
