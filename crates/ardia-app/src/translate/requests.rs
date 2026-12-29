use ardia_state::{BrowserState, TabId, Update};

use super::never_translated;
use crate::coordinator::AppCoordinator;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Asked {
    request: u64,
    revision: u64,
    on_excluded_site: bool,
}

pub(super) fn excluded(state: &BrowserState, tab: &TabId) -> bool {
    state
        .tab(tab.as_str())
        .is_some_and(|t| never_translated(&state.settings, &t.profile_id, &t.url))
}

impl AppCoordinator {
    pub(super) fn ask_to_translate(&self, tab: &TabId) -> u64 {
        let (revision, state) = self.store.current();
        let on_excluded_site = excluded(&state, tab);
        let book = &mut self.bridge.lock().translate;
        book.generations += 1;
        let request = book.generations;
        let asked = Asked {
            request,
            revision,
            on_excluded_site,
        };
        book.waiting.insert(tab.clone(), asked);
        request
    }

    pub(super) fn still_asked(&self, tab: &TabId, request: u64) -> bool {
        let asked = self.bridge.lock().translate.waiting.get(tab).copied();
        asked.is_some_and(|asked| {
            asked.request == request && (asked.on_excluded_site || !self.tab_never_translated(tab))
        })
    }

    pub(crate) fn end_requests_on_newly_excluded_sites(&self, update: &Update) {
        let book = &mut self.bridge.lock().translate;
        book.waiting.retain(|tab, asked| {
            if update.revision <= asked.revision {
                return true;
            }
            let excluded = excluded(&update.state, tab);
            let newly = excluded && !asked.on_excluded_site;
            asked.on_excluded_site = excluded;
            !newly
        });
    }
}
