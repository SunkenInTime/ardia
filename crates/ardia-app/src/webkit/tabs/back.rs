use std::collections::HashMap;
use std::sync::{Arc, Weak};

use ardia_state::actions::PageUpdate;
use ardia_state::engines::{
    self, can_switch_engine, chosen_engine, mode_engine_for, needs_chromium, site_of,
};
use ardia_state::history::same_entry;
use ardia_state::model::PageEngine;
use ardia_state::{Action, BrowserState, ProfileId, TabId};

use crate::coordinator::AppCoordinator;
use crate::webkit::page::{self, OpeningHistory, PageSpec};

pub type KeptPages = HashMap<TabId, Vec<((PageEngine, String), bool)>>;

pub(super) type MoveKey = Arc<()>;

pub(super) struct LeftPages {
    key: Weak<()>,
    pub(super) tab: TabId,
    pages: Vec<(PageEngine, String)>,
    webkit_lists_them: bool,
    history_deleted: bool,
}

impl LeftPages {
    fn under_way(&self) -> bool {
        self.key.strong_count() > 0
    }
}

fn last_from_webkit(kept: &KeptPages, tab: &TabId) -> usize {
    kept.get(tab).map_or(0, |pages| {
        let newest = pages.iter().rev();
        newest
            .take_while(|(_, webkit_lists_it)| *webkit_lists_it)
            .count()
    })
}

fn reopens(url: &str) -> bool {
    can_switch_engine(url) || needs_chromium(url)
}

pub(super) fn open_with_closed_tab_history(state: &BrowserState, spec: PageSpec) -> bool {
    let closed = state
        .tab(spec.tab.as_str())
        .filter(|_| !spec.private)
        .and_then(|listed| listed.page.pending_restore());
    if let Some(closed) = closed {
        page::copy_history(&spec.tab, &TabId::new(closed), &spec.profile);
    }
    page::open(spec).is_some()
}

impl AppCoordinator {
    fn show_back(&self, tab: &TabId, on: bool) {
        self.dispatch_quietly(Action::UpdatePage {
            tab: tab.clone(),
            update: PageUpdate {
                can_go_back: Some(on),
                ..PageUpdate::default()
            },
        });
    }

    pub(super) fn hold_pages_before(&self, tab: &TabId, to: PageEngine) -> MoveKey {
        if to == PageEngine::Webkit {
            return self.hold_pages_left(tab, self.chromium_pages_before(tab), false);
        }
        let urls = page::pages_before(tab);
        self.webkit_restored(tab, &urls);
        let pages = urls.into_iter().map(|url| (PageEngine::Webkit, url));
        self.hold_pages_left(tab, pages.collect(), true)
    }

    pub(super) fn hold_pages_left(
        &self,
        tab: &TabId,
        mut pages: Vec<(PageEngine, String)>,
        webkit_lists_them: bool,
    ) -> MoveKey {
        pages.retain(|(_, url)| reopens(url));
        let key = MoveKey::new(());
        let mut bridge = self.bridge.lock();
        let left = &mut bridge.webkit.left_pages;
        left.retain(LeftPages::under_way);
        left.push(LeftPages {
            key: Arc::downgrade(&key),
            tab: tab.clone(),
            pages,
            webkit_lists_them,
            history_deleted: false,
        });
        key
    }

    pub(crate) fn carry_history_of_reopened(&self, reopened: &[(TabId, TabId)]) {
        if reopened.is_empty() {
            return;
        }
        let state = self.store().snapshot();
        for (closed, tab) in reopened.iter().filter(|(closed, tab)| closed != tab) {
            if let Some(listed) = state.tab(tab.as_str())
                && !listed.is_incognito()
                && self.page_engine_of(&state, tab) == PageEngine::Webkit
            {
                crate::webkit::page::copy_history(
                    tab,
                    closed,
                    &state.engine_profile(&listed.profile_id),
                );
            }
        }
    }

    pub(crate) fn opening_history(&self, tab: &TabId) -> OpeningHistory {
        let bridge = self.bridge.lock();
        let book = &bridge.webkit;
        match book.webkit_listed.get(tab) {
            Some(listed) if *listed != last_from_webkit(&book.engine_back, tab) => {
                OpeningHistory::Fresh
            }
            _ => OpeningHistory::Saved,
        }
    }

    pub(crate) fn webkit_restored(&self, tab: &TabId, urls: &[String]) {
        let restored: Vec<&String> = urls.iter().filter(|url| reopens(url)).collect();
        let mut bridge = self.bridge.lock();
        let book = &mut bridge.webkit;
        let waiting = book.left_pages.iter_mut().find(|left| {
            left.tab == *tab && left.webkit_lists_them && left.pages.is_empty() && left.under_way()
        });
        if !book.webkit_listed.contains_key(tab) {
            if let Some(left) = waiting.filter(|left| !left.history_deleted) {
                let pages = restored.into_iter().cloned();
                left.pages
                    .extend(pages.map(|url| (PageEngine::Webkit, url)));
            }
            return;
        }
        let copies = last_from_webkit(&book.engine_back, tab);
        if !(1..=copies).contains(&restored.len()) {
            return;
        }
        if let Some(pages) = book.engine_back.get_mut(tab) {
            let older = pages.len() - restored.len();
            if !pages[older..].iter().map(|((_, url), _)| url).eq(restored) {
                return;
            }
            let restored = pages.split_off(older);
            if let Some(left) = waiting {
                left.pages
                    .extend(restored.into_iter().map(|(page, _)| page));
            }
            if older == 0 {
                book.engine_back.remove(tab);
            }
            book.webkit_listed.remove(tab);
            book.real_can_go_back.insert(tab.clone(), true);
        }
    }

    pub(super) fn forget_all_pages_before(&self) {
        let mut bridge = self.bridge.lock();
        let book = &mut bridge.webkit;
        book.webkit_listed
            .retain(|tab, listed| *listed != last_from_webkit(&book.engine_back, tab));
        book.engine_back.clear();
    }

    fn chromium_pages_before(&self, tab: &TabId) -> Vec<(PageEngine, String)> {
        let entries = self
            .engine_tab(tab)
            .and_then(|page| self.engine()?.navigation_entries(page).ok())
            .unwrap_or_default();
        let Some(shown) = entries.iter().position(|entry| entry.last_committed) else {
            return Vec::new();
        };
        entries
            .into_iter()
            .take(shown)
            .map(|entry| (PageEngine::Chromium, entry.url))
            .collect()
    }

    pub(super) fn keep_left_pages(&self, tab: &TabId, key: Option<&MoveKey>) {
        let Some(key) = key else {
            return;
        };
        let shows_back = {
            let mut bridge = self.bridge.lock();
            let book = &mut bridge.webkit;
            let mut under_way = book.left_pages.iter();
            let Some(at) = under_way.position(|left| left.key.as_ptr() == Arc::as_ptr(key)) else {
                return;
            };
            let left = book.left_pages.swap_remove(at);
            if left.pages.is_empty() && !left.history_deleted {
                return;
            }
            book.real_can_go_back.remove(tab);
            if !left.pages.is_empty() {
                let listed = left.webkit_lists_them;
                book.engine_back
                    .entry(tab.clone())
                    .or_default()
                    .extend(left.pages.into_iter().map(|page| (page, listed)));
            }
            if left.webkit_lists_them {
                let listed = last_from_webkit(&book.engine_back, tab);
                let saved = (!left.history_deleted).then_some(listed);
                book.webkit_listed
                    .insert(tab.clone(), saved.unwrap_or(usize::MAX));
            }
            book.engine_back.contains_key(tab)
        };
        self.show_back(tab, shows_back);
    }

    #[cfg(test)]
    pub(crate) fn keep_pages_before(
        &self,
        tab: &TabId,
        before: Vec<(PageEngine, String)>,
        webkit_lists_them: bool,
    ) {
        let key = self.hold_pages_left(tab, before, webkit_lists_them);
        self.keep_left_pages(tab, Some(&key));
    }

    pub(crate) fn engine_back_of(&self, tab: &TabId) -> Option<(PageEngine, String)> {
        self.bridge
            .lock()
            .webkit
            .engine_back
            .get(tab)?
            .last()
            .map(|(page, _)| page.clone())
    }

    fn forget_last_page_before(&self, tab: &TabId) {
        let mut bridge = self.bridge.lock();
        let book = &mut bridge.webkit;
        let listed = last_from_webkit(&book.engine_back, tab);
        if listed > 0 {
            book.webkit_listed.insert(tab.clone(), listed);
        }
        if let Some(pages) = book.engine_back.get_mut(tab) {
            pages.pop();
            if pages.is_empty() {
                book.engine_back.remove(tab);
            }
        }
    }

    pub(crate) fn forget_pages_deleted_by(&self, action: &Action) {
        match action {
            Action::RemoveHistory { profile, url } => {
                self.forget_pages_before(profile, |page| same_entry(page, url));
            }
            Action::RemoveHistoryPages { profile, urls } => {
                self.forget_pages_before(profile, |page| {
                    urls.iter().any(|url| same_entry(page, url))
                });
            }
            Action::ClearHistory { profile, .. } => self.forget_pages_before(profile, |_| true),
            _ => {}
        }
    }

    pub(crate) fn forget_pages_before(&self, profile: &ProfileId, deleted: impl Fn(&str) -> bool) {
        let state = self.store().snapshot();
        let cleared = state.engine_profile(profile);
        let mut emptied = Vec::new();
        {
            let mut bridge = self.bridge.lock();
            let book = &mut bridge.webkit;
            let same_history = |tab: &TabId| {
                state
                    .tab(tab.as_str())
                    .is_some_and(|listed| state.engine_profile(&listed.profile_id) == cleared)
            };
            for left in &mut book.left_pages {
                if same_history(&left.tab) {
                    left.pages.retain(|(_, url)| !deleted(url));
                    left.history_deleted = true;
                }
            }
            book.engine_back.retain(|tab, pages| {
                if !same_history(tab) {
                    return true;
                }
                pages.retain(|((_, url), _)| !deleted(url));
                if let Some(listed) = book.webkit_listed.get_mut(tab) {
                    *listed = usize::MAX;
                }
                if pages.is_empty() {
                    let own_history = book.real_can_go_back.get(tab).copied().unwrap_or(false);
                    emptied.push((tab.clone(), own_history));
                }
                !pages.is_empty()
            });
        }
        for (tab, own_history) in emptied {
            self.show_back(&tab, own_history);
        }
    }

    pub(crate) fn adjust_page_update(&self, tab: &TabId, update: &mut PageUpdate) {
        crate::webkit::swap::hold(tab, update);
        if let Some(real) = update.can_go_back {
            let mut bridge = self.bridge.lock();
            bridge.webkit.real_can_go_back.insert(tab.clone(), real);
            if !real && bridge.webkit.engine_back.contains_key(tab) {
                update.can_go_back = Some(true);
            }
        }
    }

    pub(crate) fn go_back_across_engines(&self, tab: &TabId) -> bool {
        let Some(kept) = self.engine_back_of(tab) else {
            return false;
        };
        let (kept_engine, url) = kept.clone();
        let state = self.store().snapshot();
        let Some(listed) = state.tab(tab.as_str()) else {
            return false;
        };
        if self
            .bridge
            .lock()
            .webkit
            .real_can_go_back
            .get(tab)
            .copied()
            .unwrap_or(false)
        {
            return false;
        }
        let site = site_of(&url);
        let same_site = site.is_some() && site == site_of(engines::current_url(listed));
        let engine = chosen_engine(&state.settings, &url)
            .filter(|_| same_site)
            .unwrap_or(kept_engine);
        let forced = mode_engine_for(&state, listed, &url);
        if forced.is_some_and(|forced| forced != engine) {
            self.bridge.lock().webkit.engine_back.remove(tab);
            return false;
        }
        let Some(me) = self.weak().upgrade() else {
            return false;
        };
        let from = engines::current_url(listed).to_owned();
        let navigation = listed.live.navigation.clone();
        let window = listed.window_id.clone();
        let asks = state.settings.engine_switch_asks_about_unsaved_work;
        let unsaved = asks.then(|| self.has_unsaved_work(tab));
        let tab = tab.clone();
        self.spawn(async move {
            let still = |me: &Arc<Self>| {
                let state = me.store().snapshot();
                state.tab(tab.as_str()).is_some_and(|now| {
                    engines::current_url(now) == from && now.live.navigation == navigation
                }) && me.engine_back_of(&tab).as_ref() == Some(&kept)
            };
            if let Some(unsaved) = unsaved
                && unsaved.await
            {
                if !still(&me) {
                    return;
                }
                let (title, message, confirm) = confirm_for_back(engine);
                if !me
                    .ask_confirm(Some(window), title, message, confirm)
                    .await
                    .unwrap_or(false)
                {
                    return;
                }
            }
            if !still(&me) {
                return;
            }
            let held = me.hold_page_for_swap(&tab, engine, &url, false).await;
            if !still(&me) {
                me.drop_swap(&tab, held);
                return;
            }
            me.forget_last_page_before(&tab);
            me.dispatch_quietly(Action::SetEngine {
                tab: tab.clone(),
                engine: Some(engine),
            });
            me.drop_live_page(&tab);
            me.dispatch_quietly(Action::Navigate {
                tab: tab.clone(),
                input: url.clone(),
            });
            if held.is_some() {
                me.watch_first_paint(&tab);
            }
            me.show_back(&tab, me.engine_back_of(&tab).is_some());
            me.mark_dirty();
        });
        true
    }
}

pub fn confirm_for_back(engine: PageEngine) -> (String, String, String) {
    (
        "Go back to the previous page?".to_owned(),
        format!(
            "It opens in {}, so changes you made on this page may not be saved.",
            engines::engine_name(engine)
        ),
        "Go Back".to_owned(),
    )
}
