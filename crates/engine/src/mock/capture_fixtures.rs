use super::*;

impl MockBrowserEngine {
    pub fn set_capture_source(&self, tab: EngineTabId, source: Option<&str>) -> EngineResult<()> {
        self.state.lock().tab(tab)?.info.media_capture_source_id = source.map(str::to_owned);
        Ok(())
    }

    pub fn refuse_desktop_capture(&self, tab: EngineTabId, refuse: bool) {
        let refused = &mut self.state.lock().refused_captures;
        if refuse {
            refused.insert(tab);
        } else {
            refused.remove(&tab);
        }
    }
}

impl MockState {
    pub(super) fn grant_capture(&mut self, tab: EngineTabId) -> EngineResult<()> {
        self.tab(tab)?;
        if self.refused_captures.contains(&tab) {
            return Err(EngineError::failed("the engine refused the capture"));
        }
        Ok(())
    }
}
