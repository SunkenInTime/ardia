use ardia_engine::{BrowserEngine, EngineBackend, EngineTabId};
use ardia_state::{TabId, WindowId};

use crate::coordinator::{AppCoordinator, ShellEffect};

impl AppCoordinator {
    pub(crate) fn window_of(&self, tab: &TabId) -> Option<WindowId> {
        self.store
            .snapshot()
            .tab(tab.as_str())
            .map(|tab| tab.window_id.clone())
    }

    pub(super) fn page_question_shown(&self, tab: EngineTabId) {
        let Some(tab) = self.state_tab(tab) else {
            return;
        };
        let Some(window) = self.window_of(&tab) else {
            return;
        };
        if self.is_shutting_down() {
            self.bridge.lock().asking_tab = Some(tab);
            self.touch(window.clone());
            self.mark_dirty();
        }
        self.effect(ShellEffect::InterruptHoverCards { window });
    }

    pub(crate) fn place_asking_tab(&self, engine: &dyn BrowserEngine) {
        let asking = self.bridge.lock().asking_tab.clone();
        let Some((window, asking)) = asking.and_then(|tab| Some((self.window_of(&tab)?, tab)))
        else {
            return;
        };
        let (Some(engine_window), Some(tab)) =
            (self.engine_window(&window), self.engine_tab(&asking))
        else {
            return;
        };
        let was_placed = self.placed_pages(&window).contains(&tab);
        if !was_placed && engine.backend() != EngineBackend::Linux {
            return;
        }
        self.reconcile_page_slots(&window, engine_window, &[(asking, tab)], engine);
        let placed = self.placed_pages(&window);
        if was_placed || !placed.contains(&tab) {
            return;
        }
        for page in placed {
            let on_screen = self.bridge.lock().frames_page(&window, page);
            if on_screen || engine.set_tab_slot(engine_window, page, None, &[]).is_err() {
                continue;
            }
            if let Some(slots) = self.bridge.lock().placed_slots.get_mut(&window) {
                slots.remove(&page);
            }
        }
    }

    fn placed_pages(&self, window: &WindowId) -> Vec<EngineTabId> {
        let bridge = self.bridge.lock();
        let slots = bridge.placed_slots.get(window).into_iter().flatten();
        slots
            .filter(|(_, placement)| placement.is_visible())
            .map(|(tab, _)| *tab)
            .collect()
    }

    pub(crate) fn place_every_page_again(&self) {
        self.bridge.lock().asking_tab = None;
        for window in self.shown_state().window_order.iter() {
            self.touch(window.clone());
        }
        self.mark_dirty();
    }
}
