use mobile_store::TakenEngine;
use mobile_store::ids::new_id;
use mobile_sync::companion::view::ViewSearch;
use omnibox::engines::{
    CustomSearchEngine, LEGACY_CUSTOM_KEYWORD, SearchEngine, all_engines, validate_custom_engine,
};
use omnibox::site_search::{CustomSiteSearch, same_shortcut};

use crate::core::Inner;
use crate::error::CoreResult;

fn free_shortcut(wanted: &str, sites: &[CustomSiteSearch], engines: &[SearchEngine]) -> String {
    let taken = |shortcut: &str| {
        engines.iter().any(|e| same_shortcut(&e.keyword, shortcut))
            || sites.iter().any(|s| same_shortcut(&s.keyword, shortcut))
    };
    let mut shortcut = wanted.to_owned();
    let mut next = 2;
    while taken(&shortcut) {
        shortcut = format!("{wanted}{next}");
        next += 1;
    }
    shortcut
}

fn engine_of(
    search: &ViewSearch,
    own: &[CustomSearchEngine],
    sites: &[CustomSiteSearch],
) -> Option<TakenEngine> {
    let wanted = &search.engine_id;
    let engines = all_engines(own, &[], "");
    if engines.iter().any(|e| !e.custom && &e.id == wanted) {
        return Some(TakenEngine::Known(wanted.clone()));
    }
    let listed = search.custom_engines.iter().find(|e| &e.id == wanted);
    let (name, shortcut, url) = match listed {
        Some(engine) => (engine.name.as_str(), engine.keyword.as_str(), &engine.url),
        None if wanted == "custom" => {
            ("Custom", LEGACY_CUSTOM_KEYWORD, search.custom_url.as_ref()?)
        }
        None => return None,
    };
    if let Some(same) = own.iter().find(|e| e.url == url.trim()) {
        return Some(TakenEngine::Known(same.id.clone()));
    }
    let shortcut = free_shortcut(shortcut.trim(), sites, &engines);
    let mut engine =
        validate_custom_engine(name, &shortcut, url, "", sites, &engines, None).ok()?;
    engine.id = new_id();
    Some(TakenEngine::Added(engine))
}

impl Inner {
    pub(crate) fn take_mac_engine(&self, search: Option<&ViewSearch>) -> CoreResult<()> {
        let Some(search) = search else {
            return Ok(());
        };
        let _saving = self.omnibox.saving.lock();
        let find = |own: &[_], sites: &[_]| engine_of(search, own, sites);
        if self.store.take_search_engine(find)? {
            self.engines_changed();
        }
        Ok(())
    }
}
