use std::collections::HashSet;

use chrono::{Local, LocalResult, NaiveDate, TimeZone};
use state::history::{History, HistoryEntry};

use crate::pages::history_model::{self, RowSelection, RowUrls, matches_query};
use crate::primitives::virtual_list::sections::Place;

pub struct Row {
    pub entry: HistoryEntry,
    pub first: bool,
    pub last: bool,
}

#[derive(Default)]
pub struct Layout {
    pub days: Vec<String>,
    pub rows: Vec<Row>,
    pub items: Vec<Place>,
}

impl RowUrls for Vec<String> {
    fn len(&self) -> usize {
        Vec::len(self)
    }

    fn url(&self, at: usize) -> &str {
        &self[at]
    }

    fn position(&self, url: &str) -> Option<usize> {
        self.iter().position(|known| known == url)
    }
}

impl Layout {
    pub fn urls(&self) -> Vec<String> {
        self.rows.iter().map(|row| row.entry.url.clone()).collect()
    }

    pub fn stacked(&self, header: f32, row: f32) -> Vec<(f32, f32)> {
        let mut top = 0.0;
        let place = |item: &Place| {
            let height = match item {
                Place::Header(_) => header,
                Place::Row(_) => row,
            };
            let at = top;
            top += height;
            (at, height)
        };
        self.items.iter().map(place).collect()
    }
}

fn local_date(ms: i64) -> Option<NaiveDate> {
    match Local.timestamp_millis_opt(ms) {
        LocalResult::Single(at) | LocalResult::Ambiguous(at, _) => Some(at.date_naive()),
        LocalResult::None => None,
    }
}

pub fn day_start(ms: i64) -> i64 {
    let Some(date) = local_date(ms) else {
        return ms;
    };
    date.and_hms_opt(0, 0, 0)
        .and_then(|midnight| Local.from_local_datetime(&midnight).earliest())
        .map_or(ms, |at| at.timestamp_millis())
}

pub fn next_day_start(start: i64) -> i64 {
    let Some(next) = local_date(start).and_then(|date| date.succ_opt()) else {
        return start + 86_400_000;
    };
    next.and_hms_opt(0, 0, 0)
        .and_then(|midnight| Local.from_local_datetime(&midnight).earliest())
        .map_or(start + 86_400_000, |at| at.timestamp_millis())
}

pub fn day_label(start: i64, now: i64) -> String {
    let today = day_start(now);
    history_model::day_label(start, local_date(start), [today, day_start(today - 1)])
}

pub fn entries_newest_first(history: &History) -> Vec<&HistoryEntry> {
    let mut entries: Vec<&HistoryEntry> = history.entries().collect();
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.last_visit));
    entries
}

pub fn layout_history(entries: &[&HistoryEntry], query: &str, now: i64) -> Layout {
    let mut layout = Layout::default();
    let (mut from, mut to) = (i64::MAX, i64::MIN);
    for entry in entries {
        if !matches_query(query, &[&entry.title, &entry.url]) {
            continue;
        }
        let first = entry.last_visit < from || entry.last_visit >= to;
        if first {
            from = day_start(entry.last_visit);
            to = next_day_start(from);
            if let Some(previous) = layout.rows.last_mut() {
                previous.last = true;
            }
            layout.days.push(day_label(from, now));
            layout.items.push(Place::Header(layout.days.len() - 1));
        }
        layout.items.push(Place::Row(layout.rows.len()));
        layout.rows.push(Row {
            entry: (*entry).clone(),
            first,
            last: false,
        });
    }
    if let Some(previous) = layout.rows.last_mut() {
        previous.last = true;
    }
    layout
}

pub fn shown_rows(urls: &[String], s: &RowSelection) -> RowSelection {
    let visible: HashSet<&str> = urls.iter().map(String::as_str).collect();
    let kept = |url: &String| visible.contains(url.as_str());
    RowSelection {
        selected: s.selected.iter().filter(|url| kept(url)).cloned().collect(),
        anchor: s.anchor.clone().filter(kept),
        cursor: s.cursor.clone().filter(kept),
    }
}
