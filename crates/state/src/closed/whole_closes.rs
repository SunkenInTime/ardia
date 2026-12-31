use super::{ClosedEntry, ClosedLists, MAX_CLOSED_TABS, SharedList};
use crate::json::Fields;
use crate::state::BrowserState;
use crate::{EntryId, Millis};
use std::collections::HashSet;
use std::sync::Arc;

const ORDER: &str = "orderWithinMillisecond";

impl ClosedEntry<'_> {
    pub(super) fn close_order(&self) -> (Millis, u64) {
        let extra = match self {
            Self::Tab(c) => &c.extra,
            Self::Window(c) => &c.extra,
            Self::Group(c) => &c.extra,
        };
        let order = extra.get(ORDER).and_then(|n| n.as_u64()).unwrap_or(0);
        (self.closed_at(), order)
    }
}

pub(crate) fn settle_closed_tabs(next: &mut BrowserState, before: &Arc<ClosedLists>, now: Millis) {
    if Arc::ptr_eq(&next.closed, before) {
        return;
    }
    let lists = Arc::make_mut(&mut next.closed);
    if let Some(last) = before.newest(|_| true).filter(|e| e.closed_at() == now) {
        let order = last.close_order().1.saturating_add(1);
        order_new(
            &mut lists.tabs,
            &before.tabs,
            order,
            |c| &c.id,
            |c| &mut c.extra,
        );
        order_new(
            &mut lists.groups,
            &before.groups,
            order,
            |c| &c.id,
            |c| &mut c.extra,
        );
        order_new(
            &mut lists.windows,
            &before.windows,
            order,
            |c| &c.id,
            |c| &mut c.extra,
        );
    }
    if lists.tabs.len() > MAX_CLOSED_TABS {
        lists.keep_newest(before);
    }
}

fn order_new<T: Clone>(
    rows: &mut SharedList<T>,
    before: &[T],
    order: u64,
    id: impl Fn(&T) -> &EntryId,
    extra: impl Fn(&mut T) -> &mut Fields,
) {
    if rows.is_empty() || std::ptr::eq(rows.as_slice(), before) {
        return;
    }
    let known: HashSet<_> = before.iter().map(&id).collect();
    let added = |row: &T| !known.contains(id(row));
    let Some(first) = rows.iter().position(added) else {
        return;
    };
    let changed = &mut rows[first..];
    changed.sort_by_key(added);
    for row in changed.iter_mut().rev().take_while(|row| added(row)) {
        extra(row).insert(ORDER.into(), order.into());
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
