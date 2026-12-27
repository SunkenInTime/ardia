use ardia_state::{TabId, WindowId};
use gpui::AnyWindowHandle;

use super::HostCall;

use crate::host_data::HostTopics;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum KeyboardHolder {
    #[default]
    Ardia,
    Page,
}

impl super::MockUiHost {
    pub(super) fn note_gpui_window(&self, id: &WindowId, handle: AnyWindowHandle) {
        self.recorded.lock().gpui_windows.insert(id.clone(), handle);
    }

    pub(super) fn separate_page_has_keyboard_in(&self, window: AnyWindowHandle) -> bool {
        let recorded = self.recorded.lock();
        let holder = recorded
            .page_with_keyboard_in
            .as_ref()
            .and_then(|id| recorded.gpui_windows.get(id));
        recorded.page_views_never_attach
            && recorded.keyboard == KeyboardHolder::Page
            && holder.is_some_and(|holder| holder.window_id() == window.window_id())
    }

    pub(super) fn give_page_keyboard(&self, tab_id: TabId) -> Option<bool> {
        let shown_in = self
            .store
            .snapshot()
            .tab(tab_id.as_str())
            .map(|tab| tab.window_id.clone());
        let (page, refused) = {
            let mut recorded = self.recorded.lock();
            recorded.page_with_keyboard_in = shown_in;
            recorded.page_focus_asks.push(tab_id.clone());
            recorded.keyboard = KeyboardHolder::Page;
            let (page, _) = *recorded.views.get(&tab_id)?;
            (page, recorded.page_focus_refused.contains(&tab_id))
        };
        self.record(HostCall::FocusPage { tab: tab_id });
        (page != 0).then_some(!refused)
    }
}

#[cfg(test)]
impl super::MockUiHost {
    pub(crate) fn page_has_keyboard(&self) -> bool {
        self.recorded.lock().keyboard == KeyboardHolder::Page
    }

    pub(crate) fn give_keyboard_to(&self, holder: KeyboardHolder) {
        self.recorded.lock().keyboard = holder;
    }
}

#[derive(Default)]
pub(super) struct SwitcherKeys {
    pub(super) up: bool,
    pub(super) queued: usize,
}

impl super::MockUiHost {
    pub fn close_menu(&self, keys_up: bool) {
        let mut recorded = self.recorded.lock();
        recorded.switcher_keys.up = keys_up;
        recorded.menus.native_menu_open = false;
        drop(recorded);
        self.signal.emit(HostTopics::MENU_CLOSED);
    }

    #[cfg(test)]
    pub(crate) fn hold_switcher_keys(&self, held: bool) {
        self.recorded.lock().switcher_keys.up = !held;
    }

    pub fn queue_switcher_keys(&self, queued: usize) {
        self.recorded.lock().switcher_keys.queued = queued;
        if queued == 0 {
            self.signal.emit(HostTopics::SWITCHER_KEYS);
        }
    }
}
