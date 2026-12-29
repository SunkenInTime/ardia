use ardia_state::actions::{Action, PageUpdate};
use ardia_state::tabs::Tab;
use ardia_state::{BrowserState, TabId};

use crate::coordinator::AppCoordinator;

impl AppCoordinator {
    pub(crate) fn has_only_its_first_load(&self, state: &BrowserState, source: &TabId) -> bool {
        let Some(listed) = state.tab(source.as_str()) else {
            return false;
        };
        let holder = ardia_state::pin_share::holder_of_page(Some(&**listed)).unwrap_or(source);
        let live = ardia_state::pin_share::live_page_of(state, holder);
        let asked_for = listed.page.navigation().unwrap_or(&listed.url);
        !ardia_state::tabs::is_blank_address(asked_for)
            && self
                .engine()
                .zip(self.engine_tab(&live))
                .and_then(|(engine, page)| engine.tab_info(page).ok())
                .is_some_and(|info| {
                    (info.committed_initial
                        || ardia_state::tabs::is_blank_address(&info.committed_url))
                        && !info.can_go_back
                        && !info.can_go_forward
                })
    }

    pub(crate) fn copies_first_load(
        &self,
        state: &BrowserState,
        source: &TabId,
        copy: &Tab,
    ) -> bool {
        if !self.has_only_its_first_load(state, source) {
            return false;
        }
        if let Some(asked_for) = copy.page.navigation().filter(|url| *url != copy.url) {
            self.dispatch_quietly(Action::UpdatePage {
                tab: copy.id.clone(),
                update: PageUpdate {
                    url: Some(asked_for.to_owned()),
                    ..PageUpdate::default()
                },
            });
        }
        true
    }
}
