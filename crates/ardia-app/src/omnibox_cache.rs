use std::collections::{BTreeMap, btree_map::Entry};
use std::path::PathBuf;
use std::sync::{Arc, mpsc::channel};

use ardia_engine::desktop::profile_folder_on_disk;
use ardia_state::history::{History, HistoryEntry};
use ardia_state::omnibox::local_store::{
    Browsing, LocalPage, LocalStore, MOST_PAGES, StorablePage,
};
use ardia_state::platform::PlatformProfile;
use ardia_state::{BrowserState, Interest, Subscription, Topics};

use crate::coordinator::AppCoordinator;
use crate::quit_stops::{Ends, one_that_runs};
use crate::reconcile::canonical_profile_folder;

pub(crate) type Following = (Subscription, Ends);

struct Cache {
    pages: LocalStore,
    written: Option<Arc<History>>,
}

struct Caches<R> {
    chromium_dir: PathBuf,
    recall: R,
    open: BTreeMap<String, Cache>,
}

impl<R: Fn(String, History)> Caches<R> {
    fn follow(&mut self, state: &BrowserState) {
        let mut folders = BTreeMap::new();
        for profile in state.profile_order.iter().filter(|p| !p.is_incognito()) {
            let folder = folders.entry(canonical_profile_folder(state, profile));
            folder.or_insert_with(|| state.engine_profile(profile));
        }
        self.open.retain(|folder, _| folders.contains_key(folder));
        for (folder, engine) in folders {
            if let Err(problem) = self.copy(state, folder, engine) {
                log::warn!("a profile's suggestions weren't saved for the next launch: {problem}");
            }
        }
    }

    fn copy(&mut self, state: &BrowserState, folder: String, engine: String) -> anyhow::Result<()> {
        let platform = PlatformProfile::current();
        let windows = platform.capabilities.engine_uses_windows_profile_layout();
        let on_disk = profile_folder_on_disk(&folder, windows);
        let profile_dir = self.chromium_dir.join(on_disk);
        if !crate::user_scripts::plain_name(&folder) || !profile_dir.is_dir() {
            return Ok(());
        }
        let Cache { pages, written } = match self.open.entry(folder) {
            Entry::Occupied(open) => open.into_mut(),
            Entry::Vacant(place) => {
                let pages = LocalStore::open(&profile_dir)?;
                let saved = pages.query_instant("", 0, MOST_PAGES).into_iter();
                let last_launch = History::from_entries(saved.map(entry_of));
                (self.recall)(engine.clone(), last_launch);
                let written = None;
                place.insert(Cache { pages, written })
            }
        };
        let Some(history) = state.history.settled(&engine) else {
            return Ok(());
        };
        let last = written.take();
        if last.as_ref().is_none_or(|last| !Arc::ptr_eq(last, history)) {
            let delta = last.as_ref().and_then(|last| history.changed_since(last));
            match delta.filter(|delta| delta.removed.is_empty()) {
                Some(delta) => pages.record_history(pages.sync_ticket(), &stored(delta.changed)),
                None => pages.replace_history(&stored(history.recent(MOST_PAGES))),
            }?;
        }
        *written = Some(Arc::clone(history));
        Ok(())
    }
}

fn stored(entries: Vec<&HistoryEntry>) -> Vec<StorablePage> {
    let pages = entries.into_iter().cloned().map(|entry| LocalPage {
        url: entry.url,
        title: entry.title,
        visit_count: entry.visits,
        last_visit_ms: entry.last_visit,
        favicon_url: entry.favicon,
        ..LocalPage::default()
    });
    let regular = |page| StorablePage::new(Browsing::Regular, &page);
    pages.filter_map(regular).collect()
}

fn entry_of(page: LocalPage) -> HistoryEntry {
    HistoryEntry {
        url: page.url,
        title: page.title,
        favicon: page.favicon_url,
        visits: page.visit_count,
        last_visit: page.last_visit_ms,
        visit_times: Vec::new(),
        earlier_visit: None,
    }
}

impl AppCoordinator {
    pub(crate) fn start_omnibox_cache(&self, chromium_dir: PathBuf) {
        let (changed, changes) = channel();
        let _ = changed.send(());
        let topics = Interest::Topics(Topics::HISTORY | Topics::PROFILES);
        let subscription = self.store().subscribe(topics, move |_| {
            let _ = changed.send(());
        });
        let (runs, worker) = one_that_runs();
        let (store, app) = (Arc::downgrade(self.store()), self.weak());
        let token = crate::counted::token();
        let started =
            crate::counted::utility_under("ardia-omnibox-cache", token.clone(), move || {
                let _runs = runs;
                let recall = move |engine: String, last_launch| {
                    if let Some(app) = app.upgrade() {
                        app.post_effect_under(token.clone(), move |app| {
                            app.store()
                                .commit_histories(|map| map.recall(&engine, last_launch));
                        });
                    }
                };
                let mut caches = Caches {
                    chromium_dir,
                    recall,
                    open: BTreeMap::new(),
                };
                while changes.recv().is_ok() {
                    while changes.try_recv().is_ok() {}
                    if let Some(state) = store.upgrade().map(|store| store.snapshot()) {
                        caches.follow(&state);
                    }
                }
            });
        if let Err(problem) = started {
            log::warn!("the last launch's suggestions can't be used: {problem}");
        }
        *self.omnibox_cache.lock() = Some((subscription, worker));
    }
}

#[cfg(test)]
mod tests;
