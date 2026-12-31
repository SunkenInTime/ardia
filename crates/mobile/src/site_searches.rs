use mobile_store::SettingKey;
use mobile_store::ids::new_id;
use omnibox::engines::validate_custom_engine;
use omnibox::safety::{LONGEST_QUERY, clamp_text};
use omnibox::site_search::{
    CustomSiteSearch, POPULAR_SITE_SEARCHES, ScopeKind, ScopeSources, SearchScope, keyword_scope,
    offered_site_search, scoped_search_url, validate_site_search, without_engine_shortcuts,
};

use crate::browsing::web_page_url;
use crate::core::Inner;
use crate::error::CoreResult;
use crate::events::CoreEvent;
use crate::omnibox::Omnibox;

const LONGEST_SCOPE_INPUT: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SavedSearchKind {
    Site,
    Engine,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SiteSearchInfo {
    pub id: String,
    pub name: String,
    pub keyword: String,
    pub url: String,
    pub host: String,
    pub brand_color: Option<String>,
}

impl From<CustomSiteSearch> for SiteSearchInfo {
    fn from(site: CustomSiteSearch) -> Self {
        Self {
            host: site.host(),
            id: site.id,
            name: site.name,
            keyword: site.keyword,
            url: site.url,
            brand_color: site.brand_color,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SiteSearchSave {
    Saved { search: SiteSearchInfo },
    Refused { message: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SearchScopeKind {
    Engine,
    Site,
    History,
    Provider,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SearchScopeInfo {
    pub kind: SearchScopeKind,
    pub name: String,
    pub host: String,
    pub url: String,
    pub engine_id: Option<String>,
    pub custom_site_id: Option<String>,
    pub brand_color: Option<String>,
}

impl From<SearchScope> for SearchScopeInfo {
    fn from(scope: SearchScope) -> Self {
        Self {
            kind: match scope.kind {
                ScopeKind::Engine => SearchScopeKind::Engine,
                ScopeKind::Site => SearchScopeKind::Site,
                ScopeKind::History => SearchScopeKind::History,
                ScopeKind::Provider => SearchScopeKind::Provider,
            },
            name: scope.name,
            host: scope.host,
            url: scope.url,
            engine_id: scope.engine_id,
            custom_site_id: scope.custom_site_id,
            brand_color: scope.brand_color,
        }
    }
}

impl Inner {
    pub(crate) fn engines_changed(&self) {
        self.reload_engines();
        let keys = vec![SettingKey::SearchEngine];
        self.hub.send(CoreEvent::SettingsChanged { keys });
    }
}

impl Omnibox {
    fn saved(&self, kind: SavedSearchKind) -> Vec<CustomSiteSearch> {
        match kind {
            SavedSearchKind::Site => self.inner.store.custom_site_searches(),
            SavedSearchKind::Engine => self.inner.store.custom_search_engines(),
        }
    }

    fn update<T>(
        &self,
        kind: SavedSearchKind,
        change: impl FnOnce(&mut Vec<CustomSiteSearch>) -> T,
    ) -> CoreResult<T> {
        let store = &self.inner.store;
        if kind == SavedSearchKind::Site {
            return Ok(store.update_custom_site_searches(change)?);
        }
        let changed = store.update_custom_search_engines(change)?;
        self.inner.engines_changed();
        Ok(changed)
    }

    fn with_sources<T>(&self, work: impl FnOnce(&ScopeSources<'_>) -> T) -> T {
        let (engines, _) = self.inner.omnibox.engines();
        let custom_sites = without_engine_shortcuts(
            self.inner.store.custom_site_searches(),
            engines.iter().map(|engine| engine.keyword.as_str()),
        );
        work(&ScopeSources {
            engines: &engines,
            custom_sites: &custom_sites,
            hosts: &[],
            providers: &[],
            hosts_sorted: true,
        })
    }

    fn known_scope(&self, scope: SearchScopeInfo) -> Option<SearchScope> {
        let (engines, _) = self.inner.omnibox.engines();
        let fallback = matches!(
            scope.kind,
            SearchScopeKind::History | SearchScopeKind::Provider
        );
        let known = if scope.url.is_empty() {
            fallback
        } else {
            engines.iter().any(|engine| engine.url == scope.url)
                || POPULAR_SITE_SEARCHES
                    .iter()
                    .any(|site| site.url == scope.url)
                || self
                    .inner
                    .store
                    .custom_site_searches()
                    .iter()
                    .any(|site| site.url == scope.url)
        };
        known.then_some(SearchScope {
            kind: match scope.kind {
                SearchScopeKind::Engine => ScopeKind::Engine,
                SearchScopeKind::Site => ScopeKind::Site,
                SearchScopeKind::History => ScopeKind::History,
                SearchScopeKind::Provider => ScopeKind::Provider,
            },
            name: scope.name,
            host: scope.host,
            url: scope.url,
            engine_id: scope.engine_id,
            provider_id: None,
            custom_site_id: scope.custom_site_id,
            brand_color: scope.brand_color,
        })
    }
}

#[uniffi::export]
impl Omnibox {
    #[must_use]
    pub fn site_searches(&self, kind: SavedSearchKind) -> Vec<SiteSearchInfo> {
        let saved = self.saved(kind).into_iter();
        saved.map(SiteSearchInfo::from).collect()
    }

    pub fn save_site_search(
        &self,
        kind: SavedSearchKind,
        id: Option<String>,
        name: String,
        keyword: String,
        url: String,
        brand_color: String,
    ) -> CoreResult<SiteSearchSave> {
        let _saving = self.inner.omnibox.saving.lock();
        let sites = self.saved(SavedSearchKind::Site);
        let (engines, _) = self.inner.omnibox.engines();
        let check = match kind {
            SavedSearchKind::Site => validate_site_search,
            SavedSearchKind::Engine => validate_custom_engine,
        };
        let saved = self.update(kind, |saved| {
            let checked = check(
                &name,
                &keyword,
                &url,
                &brand_color,
                &sites,
                &engines,
                id.as_deref(),
            );
            let mut site = match checked {
                Ok(site) => site,
                Err(message) => return SiteSearchSave::Refused { message },
            };
            if let Some(id) = &id {
                let Some(slot) = saved.iter_mut().find(|s| &s.id == id) else {
                    return SiteSearchSave::Refused {
                        message: "That search no longer exists.".into(),
                    };
                };
                site.id.clone_from(id);
                slot.clone_from(&site);
            } else {
                site.id = new_id();
                saved.push(site.clone());
            }
            SiteSearchSave::Saved {
                search: site.into(),
            }
        })?;
        Ok(saved)
    }

    pub fn remove_site_search(&self, kind: SavedSearchKind, id: String) -> CoreResult<bool> {
        let removed = self.update(kind, |saved| {
            let before = saved.len();
            saved.retain(|site| site.id != id);
            saved.len() != before
        })?;
        if removed && kind == SavedSearchKind::Engine {
            self.inner.store.unchoose_search_engine(&id)?;
            self.inner.engines_changed();
        }
        Ok(removed)
    }

    #[must_use]
    pub fn offered_search_scope(
        &self,
        typed: String,
        completion: String,
    ) -> Option<SearchScopeInfo> {
        let typed = clamp_text(&typed, LONGEST_SCOPE_INPUT);
        let completion = clamp_text(&completion, LONGEST_SCOPE_INPUT);
        self.with_sources(|sources| offered_site_search(&typed, &completion, sources))
            .map(SearchScopeInfo::from)
    }

    #[must_use]
    pub fn keyword_search_scope(&self, text: String) -> Option<SearchScopeInfo> {
        let text = clamp_text(&text, LONGEST_SCOPE_INPUT);
        self.with_sources(|sources| keyword_scope(&text, sources))
            .map(SearchScopeInfo::from)
    }

    #[must_use]
    pub fn scoped_search_url(&self, scope: SearchScopeInfo, query: String) -> Option<String> {
        let known = self.known_scope(scope)?;
        let (_, engine) = self.inner.omnibox.engines();
        web_page_url(&scoped_search_url(
            &known,
            &clamp_text(&query, LONGEST_QUERY),
            &engine,
        ))
    }
}
