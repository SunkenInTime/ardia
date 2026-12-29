use super::*;

impl BrowserState {
    pub(super) fn tear_off(
        &self,
        tabs: &[TabId],
        frame: Option<Frame>,
        now: Millis,
        ids: &IdGen,
    ) -> Result<(BrowserState, Outcome), ActionError> {
        let mut seen = HashSet::new();
        let tabs: Vec<TabId> = tabs.iter().filter(|t| seen.insert(*t)).cloned().collect();
        let mut next = self.clone();
        let mut tx = Tx::new(&mut next, now, ids);
        let (window, blank) = tx.open_torn_off_window(&tabs, frame)?;
        let out = std::mem::take(&mut tx.out);
        let (opened, out) = next.settled_with(self, now, ids, Some(out), &HashSet::new(), None);
        let mut next = opened.clone();
        let mut tx = Tx::new(&mut next, now, ids);
        tx.out = out;
        tx.move_torn_off(&tabs, &window, &blank)?;
        let out = std::mem::take(&mut tx.out);
        let opened = BrowserState {
            focus_order: Arc::clone(&self.focus_order),
            ..opened
        };
        Ok(next.settled_with(&opened, now, ids, Some(out), &HashSet::new(), None))
    }
}
