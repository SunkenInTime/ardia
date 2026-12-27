use ardia_engine::{EngineEvent, EngineTabId, EngineWindowId};

use crate::AppCoordinator;
use crate::counted::Counted;

#[derive(Default)]
pub(crate) struct MovedPages(Vec<Counted<(EngineWindowId, EngineTabId)>>);

impl MovedPages {
    pub(crate) fn note(&mut self, app: &AppCoordinator, event: &EngineEvent) {
        match *event {
            EngineEvent::TabRemoved { window, tab } => self.0.push(Counted::new((window, tab))),
            EngineEvent::TabInserted { window, tab, .. } if app.state_window(window).is_some() => {
                self.0.retain(|page| page.get().1 != tab);
            }
            _ => {}
        }
    }

    pub(crate) fn let_go(self, app: &AppCoordinator) {
        for page in self.0 {
            page.run(|(window, tab)| {
                if app.moved_outside(window, tab) {
                    log::info!("{tab} moved to a window that isn't Ardia's, so its tab closes");
                    app.on_tab_will_close(tab);
                }
            });
        }
    }
}

impl AppCoordinator {
    fn moved_outside(&self, window: EngineWindowId, tab: EngineTabId) -> bool {
        let still_listed = {
            let bridge = self.bridge.lock();
            bridge
                .tabs
                .by_right(&tab)
                .and_then(|state_tab| bridge.tab_home(state_tab))
                .and_then(|home| bridge.windows.by_left(home))
                .is_some_and(|home| *home == window && !bridge.closing_windows.contains_key(home))
        };
        still_listed
            && !self.engine_is_quitting()
            && self
                .engine()
                .and_then(|engine| engine.tab_info(tab).ok())
                .is_some_and(|page| !page.closed)
    }
}
