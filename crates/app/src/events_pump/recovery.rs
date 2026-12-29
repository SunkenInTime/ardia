use std::collections::HashMap;
use std::time::{Duration, Instant};

use engine::{EngineBackend, EngineEvent, EngineTabId};
use state::TabId;
use state::omnibox::typed_redirects::is_http_url;

use crate::coordinator::AppCoordinator;
use crate::counted;

#[derive(Default)]
pub(super) struct RendererRecoveries {
    pending: HashMap<EngineTabId, counted::Counted<TabId>>,
}

impl RendererRecoveries {
    pub(super) fn note(&mut self, app: &AppCoordinator, event: &EngineEvent) {
        match event {
            EngineEvent::RendererGone {
                tab,
                status,
                code: 15,
            } if status == "killed" && app.backend() != EngineBackend::Windows => {
                if let Some(id) = app.state_tab(*tab) {
                    self.pending.insert(*tab, counted::Counted::new(id));
                }
            }
            EngineEvent::RendererGone { tab, .. }
            | EngineEvent::TabWillClose { tab }
            | EngineEvent::TabRemoved { tab, .. }
            | EngineEvent::LoadingChanged { tab, loading: true }
            | EngineEvent::UrlChanged { tab, .. }
            | EngineEvent::DocumentCommitted { tab } => {
                self.pending.remove(tab);
            }
            _ => {}
        }
    }

    pub(super) fn finish(self, app: &AppCoordinator) {
        for (page, tab) in self.pending {
            tab.run(|id| app.recover_terminated_page(&id, page));
        }
    }
}

fn take_attempt(last: &mut Option<Instant>, now: Instant) -> bool {
    if last.is_some_and(|at| now.saturating_duration_since(at) < Duration::from_secs(60)) {
        return false;
    }
    *last = Some(now);
    true
}

impl AppCoordinator {
    fn recover_terminated_page(&self, tab: &TabId, page: EngineTabId) {
        let state = self.store().snapshot();
        let Some(listed) = state.tab(tab.as_str()) else {
            return;
        };
        let window = &listed.window_id;
        if self.pages_end_with_the_app()
            || !listed.page.has_page()
            || !is_http_url(&listed.url)
            || !state
                .window(window.as_str())
                .is_some_and(|w| crate::reconcile::shown_tabs(&state, w).contains(tab))
            || !crate::host_window::is_visible(self, window)
            || self.is_webkit_page(tab)
            || self.engine_is_quitting()
        {
            return;
        }
        let Some(engine) = self.engine() else {
            return;
        };
        let Ok(info) = engine.tab_info(page) else {
            return;
        };
        if info.closed
            || info.discarded
            || info.frozen
            || info.loading
            || info.url != info.committed_url
            || !is_http_url(&info.url)
        {
            return;
        }
        let now = self.clock_now();
        {
            let mut bridge = self.bridge.lock();
            if bridge.tabs.by_left(tab) != Some(&page)
                || bridge
                    .windows
                    .by_left(window)
                    .is_none_or(|id| bridge.closing_windows.contains_key(id))
                || bridge.runtime(tab).closing
                || bridge.runtime(tab).new_tab_shown.is_some()
                || !take_attempt(&mut bridge.runtime_mut(tab).last_renderer_recovery, now)
            {
                return;
            }
        }
        if let Err(problem) = engine.reload(page) {
            log::warn!("{tab} couldn't recover after SIGTERM: {problem}");
        }
    }

    pub(super) fn recover_dropped_events(&self, count: u64, resync: bool) {
        log::warn!("the engine dropped {count} events");
        self.invalidate_autoplay();
        if resync {
            self.resync();
        }
        self.invalidate_resize_acks_after_overflow(resync);
        self.hidden_reconcile();
        self.post(move |coordinator| {
            if resync && !coordinator.is_shutting_down() {
                coordinator.refresh_engine_bookmarks(None);
                coordinator.invalidate_engine_history();
                coordinator.extensions_changed(None);
            }
            crate::control_ops::devtools::reconcile(coordinator);
            coordinator.reconcile_control_status();
            coordinator.relist_engine_downloads();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sigterm_is_cancelled_by_a_later_navigation_close_or_different_loss() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let (app, _) = crate::coordinator::tests::plain_app();
        let tab = app.engine_tab(&app.active_tab().unwrap()).unwrap();
        let loss = |status: &str, code| EngineEvent::RendererGone {
            tab,
            status: status.into(),
            code,
        };
        let sigterm = loss("killed", 15);
        let stopped = EngineEvent::LoadingChanged {
            tab,
            loading: false,
        };
        let events = [
            sigterm.clone(),
            loss("killed", 9),
            loss("crashed", 15),
            loss("oom", 15),
            loss("launchFailed", 15),
            EngineEvent::TabWillClose { tab },
            EngineEvent::DocumentCommitted { tab },
            EngineEvent::UrlChanged {
                tab,
                url: "https://next.example/".into(),
            },
            EngineEvent::LoadingChanged { tab, loading: true },
            stopped.clone(),
        ];
        for first in &events {
            for second in &events {
                let mut batch = RendererRecoveries::default();
                batch.note(&app, first);
                batch.note(&app, second);
                let pending = second == &sigterm || (first == &sigterm && second == &stopped);
                assert_eq!(
                    batch.pending.contains_key(&tab),
                    pending,
                    "{first:?} then {second:?}"
                );
            }
        }
    }

    #[test]
    fn only_an_attempt_spends_the_next_minute_even_if_reload_fails() {
        let start = Instant::now();
        for mut trace in 0..4_usize.pow(5) {
            let mut last = None;
            let mut elapsed = 0;
            let mut due = 0;
            for _ in 0..5 {
                elapsed += [0, 1, 59, 60][trace % 4];
                trace /= 4;
                let accepted = take_attempt(&mut last, start + Duration::from_secs(elapsed));
                assert_eq!(accepted, elapsed >= due);
                if accepted {
                    due = elapsed + 60;
                }
            }
        }
    }
}
