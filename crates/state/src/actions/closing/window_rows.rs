use super::*;

#[derive(Default)]
pub(super) struct WindowRows<'a> {
    windows: HashMap<&'a WindowId, HashMap<&'a TabId, (usize, usize)>>,
}

impl<'a> WindowRows<'a> {
    pub(super) fn of(&mut self, state: &'a BrowserState, tab: &'a Tab) -> (usize, Option<usize>) {
        let rows = self.windows.entry(&tab.window_id).or_insert_with(|| {
            let mut rows = HashMap::new();
            let mut by_profile: HashMap<&ProfileId, usize> = HashMap::new();
            let order = state.windows.get(&tab.window_id).map(|w| &w.tab_ids);
            for (index, id) in order.into_iter().flatten().enumerate() {
                if let Some(tab) = state.tabs.get(id) {
                    let before = by_profile.entry(&tab.profile_id).or_default();
                    rows.entry(id).or_insert((index, *before));
                    *before += 1;
                }
            }
            rows
        });
        match rows.get(&tab.id) {
            Some((index, profile_index)) => (*index, Some(*profile_index)),
            None => (0, None),
        }
    }
}

#[derive(Default)]
pub(super) struct ClosedTabPositions<'a> {
    next: usize,
    by_profile: HashMap<&'a ProfileId, usize>,
    recorded: HashMap<&'a TabId, (usize, usize)>,
}

impl<'a> ClosedTabPositions<'a> {
    pub(super) fn record(
        &mut self,
        state: &'a BrowserState,
        order: &'a [TabId],
        at: usize,
        profile: &ProfileId,
    ) -> (usize, usize) {
        *self.recorded.entry(&order[at]).or_insert_with(|| {
            for id in &order[self.next..at] {
                if let Some(tab) = state.tabs.get(id) {
                    *self.by_profile.entry(&tab.profile_id).or_default() += 1;
                }
            }
            self.next = at;
            (at, self.by_profile.get(profile).copied().unwrap_or(0))
        })
    }
}
