use ardia_state::pin_share::same_top_app;
use ardia_state::{Action, TabId};

use super::BrowserWindowView;
use crate::msg::{Msg, RenameTarget};

impl BrowserWindowView {
    pub(crate) fn own_copy(&self, tab: TabId) -> TabId {
        let newest = self.host.store().snapshot();
        let moved = newest.tab(tab.as_str());
        let moved = moved.filter(|t| t.window_id != self.window_id);
        let here = newest.window(self.window_id.as_str());
        let Some((moved, here)) = moved.zip(here) else {
            return tab;
        };
        let listed = here.tab_ids.iter().filter_map(|id| newest.tab(id.as_str()));
        let own = listed
            .filter(|t| t.pin_key() == moved.pin_key())
            .filter(|t| t.profile_id == moved.profile_id || same_top_app(&newest, t, moved))
            .min_by_key(|t| t.profile_id != here.profile_id);
        own.map_or(tab, |t| t.id.clone())
    }

    pub(super) fn aimed_at_own_copy(&self, msg: Msg) -> Msg {
        match msg {
            Msg::PickTab { tab, toggle, range } => Msg::PickTab {
                tab: self.own_copy(tab),
                toggle,
                range,
            },
            Msg::PickTabIntoGroup(tab) => Msg::PickTabIntoGroup(self.own_copy(tab)),
            Msg::Rename(Some(RenameTarget::Tab(tab))) => {
                Msg::Rename(Some(RenameTarget::Tab(self.own_copy(tab))))
            }
            Msg::Reload { tab, hard } => Msg::Reload {
                tab: self.own_copy(tab),
                hard,
            },
            Msg::Store(Action::ReturnToPinnedUrl { tab }) => {
                Msg::Store(Action::ReturnToPinnedUrl {
                    tab: self.own_copy(tab),
                })
            }
            other => other,
        }
    }

    pub(super) fn keep_renaming_own_copy(&mut self) {
        if let Some(RenameTarget::Tab(tab)) = &self.ui.rename {
            let tab = self.own_copy(tab.clone());
            self.ui.rename = Some(RenameTarget::Tab(tab));
        }
    }
}
