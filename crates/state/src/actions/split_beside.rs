use super::*;

impl Tx<'_> {
    pub(super) fn split_beside(&mut self, tab: &TabId, side: SplitSide) -> Result<(), ActionError> {
        let window = self.require_listed_tab(tab)?.window_id.clone();
        self.switch_to(tab);
        self.open_split_pane(&window, side, None).map(|_| ())
    }
}
