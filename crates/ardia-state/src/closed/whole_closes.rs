use super::{ClosedLists, MAX_CLOSED_TABS};
use crate::state::BrowserState;
use std::collections::HashSet;
use std::sync::Arc;

pub(crate) fn settle_closed_tabs(next: &mut BrowserState, before: &Arc<ClosedLists>) {
    if !Arc::ptr_eq(&next.closed, before) && next.closed.tabs.len() > MAX_CLOSED_TABS {
        Arc::make_mut(&mut next.closed).keep_newest(before);
    }
}

impl ClosedLists {
    pub(super) fn keep_newest(&mut self, before: &ClosedLists) {
        let over = self.tabs.len().saturating_sub(MAX_CLOSED_TABS);
        let known: HashSet<_> = before.tabs.iter().map(|c| &c.id).collect();
        let mut older = (0..self.tabs.len()).filter(|at| known.contains(&self.tabs[*at].id));
        let mut leaving: Vec<usize> = older.by_ref().take(over).collect();
        let batch_of = |at: usize| self.tabs[at].close_batch.as_ref();
        if let Some(batch) = older.next().and_then(batch_of) {
            while leaving
                .last()
                .is_some_and(|at| batch_of(*at) == Some(batch))
            {
                leaving.pop();
            }
        }
        let mut at = 0..;
        self.tabs.retain(|_| {
            at.next()
                .is_some_and(|at| leaving.binary_search(&at).is_err())
        });
    }
}
