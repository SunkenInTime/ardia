use ardia_engine::{EngineBackend, EngineWindowId};
use ardia_state::WindowId;
use ardia_webkit::page::{Placed, available, has, place, route_keys_with};

use crate::coordinator::AppCoordinator;

pub(crate) fn second_engine_ready(backend: EngineBackend) -> bool {
    backend == EngineBackend::Windows && available()
}

impl AppCoordinator {
    pub(crate) fn place_webkit_pages(&self, window: &WindowId, engine_window: EngineWindowId) {
        if !self.offers_webkit() {
            return;
        }
        let Some(owner) = self
            .engine()
            .and_then(|engine| engine.native_window_handle(engine_window).ok())
            .map(|native| native.handle().as_ptr() as isize)
            .filter(|owner| *owner != 0)
        else {
            return;
        };
        route_keys_with(crate::page_keys::key_pressed_in_edge);
        let wanted: Vec<Placed> = {
            let bridge = self.bridge.lock();
            let holes = bridge.page_holes.get(window);
            let radii = bridge.page_slot_radii.get(window);
            bridge
                .page_slots
                .get(window)
                .into_iter()
                .flatten()
                .filter(|(tab, _)| has(tab))
                .map(|(tab, frame)| Placed {
                    tab: tab.clone(),
                    frame: *frame,
                    radius: radii
                        .into_iter()
                        .flatten()
                        .find(|(rounded, _)| rounded == tab)
                        .map_or(0.0, |(_, radius)| *radius),
                    holes: holes
                        .into_iter()
                        .flatten()
                        .filter(|(cut, _)| cut == tab)
                        .map(|(_, hole)| *hole)
                        .collect(),
                })
                .collect()
        };
        place(owner, &wanted);
    }
}

#[path = "edge_menu.rs"]
mod menu;
