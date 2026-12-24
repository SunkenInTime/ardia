use ardia_state::TabId;

use super::HostCall;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum KeyboardHolder {
    #[default]
    Ardia,
    Page,
}

impl super::MockUiHost {
    pub(super) fn separate_page_window_has_keyboard(&self) -> bool {
        let recorded = self.recorded.lock();
        recorded.page_views_never_attach && recorded.keyboard == KeyboardHolder::Page
    }

    pub(super) fn give_page_keyboard(&self, tab_id: TabId) -> Option<bool> {
        let (page, refused) = {
            let mut recorded = self.recorded.lock();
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
