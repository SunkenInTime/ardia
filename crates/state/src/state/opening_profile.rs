use crate::ids::{ProfileId, TabId, WindowId};
use crate::windows::{BrowserWindow, WindowKind};
use std::sync::Arc;

use super::BrowserState;

impl BrowserState {
    pub fn tab_profile(&self, tab: &TabId) -> ProfileId {
        self.tab(tab.as_str())
            .map_or_else(|| self.last_active_profile(), |t| t.profile_id.clone())
    }

    pub fn opening_profile(&self, window: Option<&WindowId>) -> ProfileId {
        window
            .and_then(|id| self.windows.get(id))
            .map_or_else(|| self.new_window_profile(), |w| w.profile_id.clone())
    }

    pub(crate) fn last_active_main_window(&self) -> Option<&BrowserWindow> {
        self.focus_order
            .iter()
            .filter_map(|id| self.windows.get(id))
            .find(|w| w.kind == WindowKind::Main && self.profiles.contains_key(&w.profile_id))
            .map(Arc::as_ref)
    }

    pub fn new_window_profile(&self) -> ProfileId {
        self.focus_order
            .first()
            .and_then(|id| self.windows.get(id))
            .map(|w| {
                if w.profile_id.is_incognito() {
                    w.profile_id.incognito_original()
                } else {
                    w.profile_id.clone()
                }
            })
            .filter(|p| self.profiles.contains_key(p))
            .unwrap_or_else(|| self.last_active_profile())
    }
}
