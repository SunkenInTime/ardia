use ardia_engine::{EngineBackend, EngineWindowId};
use ardia_state::WindowId;

use crate::coordinator::AppCoordinator;

pub(crate) fn second_engine_ready(_: EngineBackend) -> bool {
    false
}

impl AppCoordinator {
    pub(crate) fn install_webkit_site_rules(&self) {}

    pub(crate) fn place_webkit_pages(&self, _: &WindowId, _: EngineWindowId) {}

    pub(crate) fn webkit_menu_asked(
        &self,
        _: &ardia_state::tabs::Tab,
        _: ardia_webkit::context_menu::MenuAsk,
    ) {
    }

    pub(crate) fn web_page_menu_entries(
        &self,
        _: u64,
    ) -> Vec<ardia_ui::popovers::context_menu::MenuEntry> {
        Vec::new()
    }

    pub(crate) fn pick_from_web_page_menu(&self, _: u64, _: usize) {}

    pub(crate) fn close_web_page_menu(&self, _: u64) {}

    pub(crate) fn shown_page_suggestions(
        &self,
        _: &ardia_state::WindowId,
    ) -> Option<ardia_ui::popovers::web_page::PageSuggestions> {
        None
    }

    pub(crate) fn hover_shown_suggestion(&self, _: usize) {}

    pub(crate) fn pick_shown_suggestion(&self, _: usize) {}
}
