use ardia_state::{Action, WindowId};

use super::{HostCall, MockUiHost};

#[cfg(test)]
use std::collections::{HashMap, HashSet};
#[cfg(test)]
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(test)]
use ardia_state::TabId;

#[cfg(test)]
#[derive(Default)]
pub(super) struct NewTabHooks {
    pub(super) new_tabs: Vec<(WindowId, ardia_state::NewTab)>,
    pub(super) declined_new_tab_urls: HashSet<String>,
    pub(super) rewritten_new_tab_urls: HashMap<String, Option<String>>,
    pub(super) pending_new_tabs: HashMap<TabId, Arc<AtomicBool>>,
    pub(super) decline_open_window: bool,
    #[cfg(test)]
    pub(super) held_activation: Option<Option<(WindowId, TabId)>>,
    #[cfg(test)]
    pub(super) loads_pinned_addresses: bool,
}

impl MockUiHost {
    #[cfg(test)]
    pub(crate) fn take_new_tabs(&self) -> Vec<(WindowId, ardia_state::NewTab)> {
        std::mem::take(&mut self.recorded.lock().new_tab_hooks.new_tabs)
    }

    #[cfg(test)]
    pub(crate) fn decline_new_tab_url(&self, url: impl Into<String>) {
        self.recorded
            .lock()
            .new_tab_hooks
            .declined_new_tab_urls
            .insert(url.into());
    }

    #[cfg(test)]
    pub(crate) fn clear_declined_new_tab_urls(&self) {
        self.recorded
            .lock()
            .new_tab_hooks
            .declined_new_tab_urls
            .clear();
    }

    #[cfg(test)]
    pub(crate) fn rewrite_new_tab_url(&self, from: impl Into<String>, to: Option<String>) {
        self.recorded
            .lock()
            .new_tab_hooks
            .rewritten_new_tab_urls
            .insert(from.into(), to);
    }

    #[cfg(test)]
    pub(crate) fn clear_rewritten_new_tab_urls(&self) {
        self.recorded
            .lock()
            .new_tab_hooks
            .rewritten_new_tab_urls
            .clear();
    }

    #[cfg(test)]
    pub(crate) fn retire_pending_new_tab(&self, tab: &TabId) {
        if let Some(pending) = self
            .recorded
            .lock()
            .new_tab_hooks
            .pending_new_tabs
            .remove(tab)
        {
            pending.store(false, Ordering::Release);
        }
    }

    #[cfg(test)]
    pub(crate) fn set_decline_open_window(&self, decline: bool) {
        self.recorded.lock().new_tab_hooks.decline_open_window = decline;
    }

    #[cfg(test)]
    pub(crate) fn load_pinned_addresses(&self) {
        self.recorded.lock().new_tab_hooks.loads_pinned_addresses = true;
    }

    #[cfg(test)]
    fn load_pinned_address(&self, tab: TabId) {
        let state = self.store.snapshot();
        let home = state.tab(tab.as_str()).and_then(|t| t.pinned_url.clone());
        let Some(home) = home else {
            return;
        };
        let input = home.clone();
        self.act(Action::Navigate { tab, input });
        let state = self.store.snapshot();
        let mut tabs = state.tabs.values();
        let Some(loading) = tabs.find(|t| t.live.navigation.as_ref() == Some(&home)) else {
            return;
        };
        let update = ardia_state::actions::PageUpdate {
            url: Some(home),
            ..Default::default()
        };
        let tab = loading.id.clone();
        self.act(Action::UpdatePage { tab, update });
    }

    #[cfg(test)]
    pub(crate) fn hold_activation(&self) {
        self.recorded.lock().new_tab_hooks.held_activation = Some(None);
    }

    #[cfg(test)]
    pub(crate) fn release_activation(&self) {
        let held = self.recorded.lock().new_tab_hooks.held_activation.take();
        let (window, tab) = held.flatten().expect("a click asked for the tab");
        let state = self.store.snapshot();
        let waits = state.tab(tab.as_str()).filter(|t| t.window_id == window);
        if waits.is_some_and(|t| !t.page.has_page()) {
            self.act(Action::ActivateTab { tab });
        }
    }

    #[cfg(test)]
    fn dispatch_like_the_app(&self, action: Action) -> Option<Action> {
        let state = self.store.snapshot();
        match action {
            Action::ActivateTab { tab } => {
                let mut recorded = self.recorded.lock();
                let Some(held) = &mut recorded.new_tab_hooks.held_activation else {
                    return Some(Action::ActivateTab { tab });
                };
                let window = state.tab(tab.as_str()).map(|t| t.window_id.clone());
                *held = window.map(|window| (window, tab));
                None
            }
            Action::ReturnToPinnedUrl { tab } => {
                let loads = self.recorded.lock().new_tab_hooks.loads_pinned_addresses;
                if !loads {
                    return Some(Action::ReturnToPinnedUrl { tab });
                }
                self.load_pinned_address(tab);
                None
            }
            other => Some(other),
        }
    }

    pub(super) fn save_onboarding_impl(&self, record: crate::host::OnboardingRecord) {
        #[cfg(any(test, feature = "preview"))]
        {
            self.recorded.lock().onboarding_record = Some(record.clone());
        }
        self.record(HostCall::SaveOnboarding(record));
    }

    pub(super) fn dispatch_impl(&self, action: Action) {
        #[cfg(test)]
        if let Action::OpenWindow { .. } = &action
            && self.recorded.lock().new_tab_hooks.decline_open_window
        {
            return;
        }
        #[cfg(test)]
        let Some(action) = self.dispatch_like_the_app(action) else {
            return;
        };
        if let Action::NewTab { window, tab } = action {
            let _ = self.dispatch_new_tab_impl(window, tab);
            return;
        }
        self.act(action);
    }

    pub(super) fn dispatch_new_tab_impl(
        &self,
        window: WindowId,
        tab: ardia_state::NewTab,
    ) -> Option<crate::host::DispatchedNewTab> {
        #[cfg(test)]
        let (tab, deferred) = {
            let mut tab = tab;
            let mut deferred = false;
            let mut recorded = self.recorded.lock();
            let hooks = &mut recorded.new_tab_hooks;
            hooks.new_tabs.push((window.clone(), tab.clone()));
            if let Some(url) = tab.url.as_deref() {
                if hooks.declined_new_tab_urls.contains(url) {
                    return None;
                }
                if let Some(next) = hooks.rewritten_new_tab_urls.get(url).cloned() {
                    deferred = next.is_none();
                    tab.url = next;
                }
            }
            (tab, deferred)
        };
        match self.store.dispatch(Action::NewTab { window, tab }) {
            Ok(outcome) => outcome.tab.map(|id| {
                #[cfg(test)]
                let pending = if deferred {
                    let flag = Arc::new(AtomicBool::new(true));
                    self.recorded
                        .lock()
                        .new_tab_hooks
                        .pending_new_tabs
                        .insert(id.clone(), flag.clone());
                    Some(flag)
                } else {
                    None
                };
                #[cfg(not(test))]
                let pending = None;
                crate::host::DispatchedNewTab::new(id, pending)
            }),
            Err(error) => {
                log::debug!("mock host action failed: {error}");
                None
            }
        }
    }
}
