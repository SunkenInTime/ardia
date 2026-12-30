use std::sync::Arc;
use std::time::Duration;

use engine::{EngineEvent, EngineTabId, EngineWindowId};

use parking_lot::RwLock;
use state::windows::WindowKind;

use crate::coordinator::{AppCoordinator, ShellEffect};
use crate::screen_share::ENGINE_OPENED_POPUP;

const SHOW_WAIT: Duration = Duration::from_secs(2);

type Reading = Arc<dyn Fn() -> bool + Send + Sync>;

#[derive(Default)]
pub(crate) struct ProgramInFront(RwLock<Option<Reading>>);

impl ProgramInFront {
    fn is_ours(&self) -> bool {
        let injected = self.0.read().clone();
        injected.map_or_else(
            crate::platform::coordinator_platform::ardia_or_its_web_app_in_front,
            |reading| reading(),
        )
    }
}

impl AppCoordinator {
    pub fn set_ardia_or_its_web_app_in_front(
        &self,
        reading: impl Fn() -> bool + Send + Sync + 'static,
    ) {
        *self.feed.program_in_front.0.write() = Some(Arc::new(reading));
    }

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
                    && opener.map_or_else(
                        || self.is_incognito_window(*window),
                        |opener| self.is_installed_app_page(opener),
                    )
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
        let (made_unshown, app_link) = {
            let mut bridge = self.bridge.lock();
            let app_link = bridge
                .app_links_unshown
                .remove(&engine_window)
                .is_some_and(|(_, at)| now.saturating_duration_since(at) <= SHOW_WAIT);
            (bridge.engine_made_unshown.remove(&window), app_link)
        };
        let awaited = if app_link {
            self.feed.program_in_front.is_ours()
        } else {
            made_unshown
        };
        if !awaited {
            telemetry::counts::count("show_requests_kept_focus");
        } else if active {
            self.effect(ShellEffect::FocusWindow { window });
        }
    }

    fn blocker_keeps_behind(&self, tab: EngineTabId, disposition: &str) -> bool {
        self.engine()
            .and_then(|engine| engine.tab_info(tab).ok())
            .is_some_and(|info| crate::content_blocker::opens_behind(disposition, &info.url))
    }

    fn is_incognito_window(&self, window: EngineWindowId) -> bool {
        self.state_window(window).is_some_and(|window| {
            self.store
                .snapshot()
                .window(window.as_str())
                .is_some_and(|listed| listed.kind == WindowKind::Incognito)
        })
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
                .is_some_and(|info| state::omnibox::typed_redirects::is_http_url(&info.url))
    }
}
