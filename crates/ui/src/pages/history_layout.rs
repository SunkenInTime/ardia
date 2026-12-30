use std::cmp::Reverse;
use std::rc::Rc;
use std::sync::Arc;

use chrono::NaiveDate;
use state::history::History;

use super::history_model::{
    DAY_HEADER, HistoryRow, ROW_HEIGHT, RowUrls, day_label, day_start, local_date, next_day_start,
};
use crate::primitives::virtual_list::sections::Sections;

pub(super) type Visit = (i64, usize);

pub(super) fn newest_first(visit: Visit) -> (Reverse<i64>, usize) {
    (Reverse(visit.0), visit.1)
}

#[derive(Clone, Default)]
pub struct HistoryLayout {
    history: Option<Arc<History>>,
    visits: Rc<Vec<Visit>>,
    first_rows: Rc<[usize]>,
    days: Vec<(i64, Option<NaiveDate>)>,
    near: [i64; 2],
}

impl HistoryLayout {
    pub(super) fn new(history: &Arc<History>, visits: &Rc<Vec<Visit>>, now: i64) -> Self {
        let mut first_rows = Vec::new();
        let mut days = Vec::new();
        let mut row = 0;
        while let Some(&(at, _)) = visits.get(row) {
            let start = day_start(at);
            first_rows.push(row);
            days.push((start, local_date(start)));
            row += 1;
            let rest = &visits[row..];
            if rest
                .first()
                .is_some_and(|&(next, _)| next < next_day_start(start))
            {
                row += rest.partition_point(|&(next, _)| next >= start);
            }
        }
        let today = day_start(now);
        HistoryLayout {
            history: Some(Arc::clone(history)),
            visits: Rc::clone(visits),
            first_rows: first_rows.into(),
            days,
            near: [today, day_start(today - 1)],
        }
    }

    pub fn row(&self, at: usize) -> Option<HistoryRow> {
        let &(_, slot) = self.visits.get(at)?;
        let starts_day = |row: usize| self.first_rows.binary_search(&row).is_ok();
        Some(HistoryRow {
            entry: self.history.as_deref()?.share(slot)?,
            first: starts_day(at),
            last: at + 1 == self.visits.len() || starts_day(at + 1),
        })
    }

    pub fn day_label(&self, day: usize) -> String {
        self.days
            .get(day)
            .map_or_else(String::new, |&(start, date)| {
                day_label(start, date, self.near)
            })
    }

    pub fn sections(&self) -> Sections {
        Sections {
            first_rows: Rc::clone(&self.first_rows),
            rows: self.visits.len(),
            header_height: DAY_HEADER,
            row_height: ROW_HEIGHT,
        }
    }
}

impl RowUrls for HistoryLayout {
    fn len(&self) -> usize {
        self.visits.len()
    }

    fn url(&self, at: usize) -> &str {
        let history = self.history.as_deref();
        let entry = history.and_then(|history| history.entry_at(self.visits[at].1));
        entry.map_or("", |entry| &entry.url)
    }

    fn position(&self, url: &str) -> Option<usize> {
        let history = self.history.as_deref()?;
        let slot = history.slot_of(url)?;
        let entry = history.entry_at(slot).filter(|entry| entry.url == url)?;
        let wanted = newest_first((entry.last_visit, slot));
        self.visits
            .binary_search_by_key(&wanted, |&visit| newest_first(visit))
            .ok()
    }
}

#[cfg(test)]
pub(super) mod reference;
#[cfg(test)]
pub(super) mod tests;
