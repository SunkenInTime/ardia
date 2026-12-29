use crate::host_data::HostTopics;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum KeyboardHolder {
    #[default]
    Ardia,
    Page,
}

#[cfg(test)]
impl super::MockUiHost {
    pub(crate) fn page_has_keyboard(&self) -> bool {
        self.recorded.lock().keyboard == KeyboardHolder::Page
    }

    pub(crate) fn give_keyboard_to(&self, holder: KeyboardHolder) {
        self.recorded.lock().keyboard = holder;
    }

    pub(crate) fn page_focus_asks(&self) -> Vec<ardia_state::TabId> {
        self.recorded.lock().page_focus_asks.clone()
    }

    pub(crate) fn toast_commands(&self) -> Vec<String> {
        self.recorded.lock().toast_commands.clone()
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
