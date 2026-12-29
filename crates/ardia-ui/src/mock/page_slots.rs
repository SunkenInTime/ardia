use super::{MockUiHost, TabId};

impl MockUiHost {
    pub fn measured_page_slots(&self) -> Vec<(TabId, ardia_engine::Rect)> {
        self.recorded
            .lock()
            .page_slots
            .iter()
            .map(|(tab, slot)| (tab.clone(), slot.frame))
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn measured_slot(&self, tab: &TabId) -> Option<ardia_engine::PageSlot> {
        self.recorded
            .lock()
            .page_slots
            .iter()
            .find_map(|(id, slot)| (id == tab).then_some(*slot))
    }

    pub fn measured_page_holes_for(&self, tab: &TabId) -> Vec<ardia_engine::PageHole> {
        self.recorded
            .lock()
            .page_holes
            .iter()
            .filter(|(cut, _)| cut == tab)
            .map(|(_, hole)| *hole)
            .collect()
    }
}
