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

impl Tx<'_> {
    pub(super) fn move_torn_off_copies(
        &mut self,
        tabs: &[TabId],
        window: &WindowId,
        carried: &[Arc<TabGroup>],
    ) -> Result<Option<TabId>, ActionError> {
        let mut copies = HashMap::new();
        for id in &self.s.windows[window].tab_ids {
            if let Some(t) = self.s.tabs.get(id) {
                copies
                    .entry((t.profile_id.clone(), t.pin_key().to_owned()))
                    .or_insert_with(|| id.clone());
            }
        }
        let mut first = None;
        for tab in tabs {
            self.part_split_half(tab);
            let t = self.require_listed_tab(tab)?;
            let mirrored = (crate::tab_share::shares_tabs(self.s)
                || self.s.in_pinned_container(tab.as_str()))
            .then(|| copies.get(&(t.profile_id.clone(), t.pin_key().to_owned())))
            .flatten();
            if mirrored.is_none() {
                self.move_tab(tab, window, usize::MAX)?;
            }
            first.get_or_insert_with(|| mirrored.unwrap_or(tab).clone());
        }
        self.land_carried_groups(window, carried);
        Ok(first)
    }
}
