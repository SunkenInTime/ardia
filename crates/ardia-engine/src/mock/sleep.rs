use super::{MockBrowserEngine, MockState};
use crate::types::EngineTabId;

const RECENTLY_VISIBLE: i32 = 7;

impl MockBrowserEngine {
    pub fn set_soft_keeps(&self, tab: EngineTabId, codes: Vec<i32>) {
        self.state.lock().soft_keeps.insert(tab, codes);
    }

    pub fn set_hidden_seconds(&self, tab: EngineTabId, seconds: f64) {
        self.state.lock().hidden_seconds.insert(tab, seconds);
    }

    pub fn set_sleeps_unused_natively(&self, natively: bool) {
        self.state.lock().lacks_sleep_if_unused = !natively;
    }
}

impl MockState {
    pub(super) fn soft_keeps_when_asked(&self, tab: EngineTabId, seconds: f64) -> Vec<i32> {
        let mut codes = self.soft_keeps.get(&tab).cloned().unwrap_or_default();
        let hidden = self.hidden_seconds.get(&tab);
        if hidden.is_some_and(|hidden| *hidden >= seconds) {
            codes.retain(|code| *code != RECENTLY_VISIBLE);
        }
        codes
    }
}
