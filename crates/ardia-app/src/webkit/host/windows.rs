use ardia_engine::{EngineBackend, EngineWindowId};
use ardia_state::engines::tab_engine;
use ardia_state::model::PageEngine;
use ardia_state::windows::ToastKind;
use ardia_state::{TabId, WindowId};
use ardia_webkit::page::{Placed, available, has, load_site_rules_with, place, route_keys_with};
use ardia_webkit::site_settings::{origin_of, policy};

use crate::coordinator::AppCoordinator;

pub(crate) fn second_engine_ready(backend: EngineBackend) -> bool {
    backend == EngineBackend::Windows && available()
}

const COOKIES_BLOCKED: &str = "Opened in Chromium, because this site’s cookies are blocked";

impl AppCoordinator {
    pub(crate) fn install_webkit_site_rules(&self) {
        let me = self.weak();
        crate::covered_pages::when_sight_changes(move || {
            if let Some(app) = me.upgrade() {
                app.post(AppCoordinator::reconsider_pop_outs);
            }
        });
        let me = self.weak();
        load_site_rules_with(move |profile, origin, done| {
            let Some(app) = me.upgrade() else {
                return done();
            };
            let (owner, site) = (profile.clone(), origin.clone());
            app.load_webkit_answers(&profile, &origin, move |app| {
                if policy(&owner, &site).cookies || !app.move_site_to_chromium(&owner, &site) {
                    done();
                }
            });
        });
    }

    fn move_site_to_chromium(&self, profile: &str, origin: &str) -> bool {
        let state = self.shown_state();
        let tabs: Vec<TabId> = state
            .tabs
            .values()
            .filter(|tab| {
                state.engine_profile(&tab.profile_id) == profile
                    && tab_engine(&state, tab.id.as_str()) == PageEngine::Webkit
                    && origin_of(ardia_state::engines::current_url(tab)).as_deref() == Some(origin)
            })
            .map(|tab| tab.id.clone())
            .collect();
        for tab in &tabs {
            self.open_page_in_engine(
                tab,
                PageEngine::Chromium,
                Some(Some(PageEngine::Chromium)),
                false,
            );
            self.show_page_command_toast(tab, COOKIES_BLOCKED, ToastKind::Info);
        }
        !tabs.is_empty()
    }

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
