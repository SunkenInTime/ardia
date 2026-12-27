use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use ardia_state::live::LiveAccount;
use ardia_state::model::LiveItem;
use ardia_state::tab_use::KeptOpen;
use ardia_state::{Action, BrowserStore, Interest, Subscription, TabId, Topics, Update};
use parking_lot::Mutex;

use super::LiveHub;
use crate::coordinator::AppCoordinator;

type UnsavedWorkCheck = Arc<dyn Fn(Vec<TabId>) -> Vec<TabId> + Send + Sync>;

#[derive(Default)]
pub(super) struct WaitingTabs {
    tabs: Mutex<HashSet<TabId>>,
    held_by_page: Mutex<HashSet<TabId>>,
    closing_soon: AtomicBool,
    check: Mutex<Option<UnsavedWorkCheck>>,
    watch: Mutex<Option<Subscription>>,
}

#[derive(Default)]
pub(super) struct GithubMarks {
    login: Mutex<Option<String>>,
    another_accounts: AtomicBool,
}

impl GithubMarks {
    pub(super) fn account_changes(&self, from: Option<&LiveAccount>, to: Option<&LiveAccount>) {
        let mut login = self.login.lock();
        if let Some(from) = from {
            *login = Some(from.login.clone());
        }
        if let Some(to) = to
            && login.replace(to.login.clone()).as_ref() != Some(&to.login)
        {
            self.another_accounts.store(true, Ordering::Release);
        }
    }

    pub(super) fn are_another_accounts(&self) -> bool {
        self.another_accounts.load(Ordering::Acquire)
    }
}

impl LiveHub {
    pub(crate) fn ask_before_closing(&self, app: Weak<AppCoordinator>) {
        self.set_unsaved_work_check(Arc::new(move |tabs| {
            app.upgrade()
                .map_or_else(Vec::new, |app| app.without_unsaved_work(tabs))
        }));
    }

    pub(crate) fn set_unsaved_work_check(&self, check: UnsavedWorkCheck) {
        *self.waiting.check.lock() = Some(check);
    }

    pub(crate) fn without_unsaved_work(&self, tabs: Vec<TabId>) -> Vec<TabId> {
        let check = self.waiting.check.lock().clone();
        match check {
            Some(check) if !tabs.is_empty() => check(tabs),
            _ => tabs,
        }
    }

    pub(super) fn forget_another_accounts_marks(&self) {
        if !self.github_marks.are_another_accounts() {
            return;
        }
        self.on_main(Box::new(|hub: &LiveHub| {
            let Some(store) = &hub.store else {
                return;
            };
            for tab in store.snapshot().tabs.values() {
                if let Some(item) = tab
                    .live_item
                    .as_ref()
                    .filter(|item| item.completed && item.item_id.starts_with("github:"))
                {
                    let _ = store.dispatch(Action::SetTabLiveItem {
                        tab: tab.id.clone(),
                        live_item: Some(LiveItem {
                            completed: false,
                            ..item.clone()
                        }),
                        home: None,
                    });
                }
            }
            hub.github_marks
                .another_accounts
                .store(false, Ordering::Release);
        }));
    }

    pub(super) fn watch_waiting_tabs(&self) {
        let Some(store) = &self.store else {
            return;
        };
        let hub = self.me.clone();
        let topics =
            Topics::WINDOWS | Topics::TABS | Topics::SPLITS | Topics::LIVE | Topics::CHROME;
        let watch = store.subscribe(Interest::Topics(topics), move |update| {
            if let Some(hub) = hub.upgrade() {
                hub.close_tabs_done_waiting(update);
            }
        });
        *self.waiting.watch.lock() = Some(watch);
    }

    fn close_tabs_done_waiting(&self, update: &Update) {
        let done = {
            let mut waiting = self.waiting.tabs.lock();
            waiting.retain(|tab| update.state.tab(tab.as_str()).is_some());
            !waiting.is_empty() && {
                let open = KeptOpen::of(&update.state);
                let mut held = self.waiting.held_by_page.lock();
                held.retain(|tab| !open.keeps(tab));
                waiting
                    .iter()
                    .any(|tab| !open.keeps(tab) && !held.contains(tab))
            }
        };
        if done && !self.waiting.closing_soon.swap(true, Ordering::AcqRel) {
            self.on_main(Box::new(|hub: &LiveHub| {
                hub.waiting.closing_soon.store(false, Ordering::Release);
                hub.close_all_completed_tabs();
            }));
        }
    }

    pub(super) fn close_all_completed_tabs(&self) {
        self.close_completed_tabs_with(&self.snapshot(), None, |_| true);
    }

    pub(super) fn close_finished_tabs(
        &self,
        store: &BrowserStore,
        finished: &[TabId],
        every_folder: bool,
    ) {
        {
            let mut waiting = self.waiting.tabs.lock();
            if every_folder {
                waiting.clear();
            }
            waiting.extend(finished.iter().cloned());
        }
        let state = store.snapshot();
        let open = KeptOpen::of(&state);
        let unused: Vec<TabId> = finished
            .iter()
            .filter(|tab| !open.keeps(tab))
            .cloned()
            .collect();
        let closing = self.without_unsaved_work(unused.clone());
        {
            let mut held = self.waiting.held_by_page.lock();
            held.retain(|tab| !every_folder && !unused.contains(tab));
            held.extend(unused.into_iter().filter(|tab| !closing.contains(tab)));
        }
        if closing.is_empty() {
            return;
        }
        let closed = store.close_unless_in_use(&closing).unwrap_or_default();
        if !closed.is_empty() {
            self.waiting.tabs.lock().retain(|tab| !closed.contains(tab));
            ardia_telemetry::counts::add("live_completed_tabs_closed", closed.len() as u64);
        }
    }
}

#[cfg(test)]
mod tests;
