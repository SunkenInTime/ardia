use std::time::Duration;

use ardia_engine::{EngineEvent, EngineTabId, EngineWindowId};

use crate::coordinator::{AppCoordinator, ShellEffect};
use crate::screen_share::ENGINE_OPENED_POPUP;

const SHOW_WAIT: Duration = Duration::from_secs(2);

impl AppCoordinator {
    pub(super) fn track_strips(&self, event: &EngineEvent) {
        match event {
            EngineEvent::TabInserted {
                window,
                tab,
                opener,
                disposition,
            } => {
                let known = {
                    let mut bridge = self.bridge.lock();
                    bridge.app_links_unshown.remove(window);
                    if disposition != ENGINE_OPENED_POPUP {
                        bridge.strip_tabs.insert(*tab, *window);
                    }
                    bridge.tabs.by_right(tab).is_some()
                };
                if !known
                    && disposition == "foreground_tab"
                    && opener.is_some_and(|opener| self.is_installed_app_page(opener))
                    && !self.blocker_keeps_behind(*tab, disposition)
                {
                    let link = (*tab, self.clock_now());
                    self.bridge.lock().app_links_unshown.insert(*window, link);
                }
            }
            EngineEvent::TabRemoved { tab, .. } | EngineEvent::TabWillClose { tab } => {
                let mut bridge = self.bridge.lock();
                bridge.strip_tabs.remove(tab);
                bridge
                    .app_links_unshown
                    .retain(|_, (link, _)| *link != *tab);
            }
            EngineEvent::WindowClosed { window } => {
                let mut bridge = self.bridge.lock();
                bridge.strip_tabs.retain(|_, home| *home != *window);
                bridge.app_links_unshown.remove(window);
            }
            _ => {}
        }
    }

    pub(super) fn on_show_requested(&self, engine_window: EngineWindowId, active: bool) {
        let Some(window) = self.state_window(engine_window) else {
            return;
        };
        let now = self.clock_now();
        let awaited = {
            let mut bridge = self.bridge.lock();
            let app_link = bridge
                .app_links_unshown
                .remove(&engine_window)
                .is_some_and(|(_, at)| now.saturating_duration_since(at) <= SHOW_WAIT);
            bridge.engine_made_unshown.remove(&window) || app_link
        };
        if !awaited {
            ardia_telemetry::counts::count("show_requests_kept_focus");
        } else if active {
            self.effect(ShellEffect::FocusWindow { window });
        }
    }

    fn blocker_keeps_behind(&self, tab: EngineTabId, disposition: &str) -> bool {
        self.engine()
            .and_then(|engine| engine.tab_info(tab).ok())
            .is_some_and(|info| crate::content_blocker::opens_behind(disposition, &info.url))
    }

    fn is_installed_app_page(&self, tab: EngineTabId) -> bool {
        let in_ardia = {
            let bridge = self.bridge.lock();
            bridge.strip_tabs.contains_key(&tab)
                || bridge.popup_tabs.contains_key(&tab)
                || bridge.share.is_popup(tab)
        };
        !in_ardia
            && self
                .engine()
                .and_then(|engine| engine.tab_info(tab).ok())
                .is_some_and(|info| ardia_state::omnibox::typed_redirects::is_http_url(&info.url))
    }
}
