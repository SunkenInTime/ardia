use std::sync::Arc;

use state::history::{History, HistoryEntry};

use super::reference::{self, Layout, layout_history};
use super::{HistoryLayout, RowUrls};
use crate::pages::history_model::{
    DAY_HEADER, HistoryIndex, ROW_HEIGHT, RowSelection, all_rows, moved_cursor, searched_rows,
    shown_rows, toggled_cursor, toggled_row,
};

const HOUR: i64 = 3_600_000;
const NOW: i64 = 1_795_000_000_000;

struct Steps(u64);

impl Steps {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

fn entry(url: &str, at: i64) -> HistoryEntry {
    HistoryEntry {
        url: url.into(),
        title: "Page".into(),
        favicon: None,
        visits: 1,
        last_visit: at,
        visit_times: vec![at],
        earlier_visit: None,
    }
}

fn page(at: usize) -> String {
    format!("https://page{at}.example/")
}

fn reference_of(history: &History, query: &str, now: i64) -> Layout {
    layout_history(&reference::entries_newest_first(history), query, now)
}

pub(in crate::pages) fn assert_same(actual: &HistoryLayout, expected: &Layout, case: &str) {
    assert_eq!(actual.len(), expected.rows.len(), "{case}");
    for (at, wanted) in expected.rows.iter().enumerate() {
        let row = actual.row(at).expect(case);
        assert_eq!(*row.entry, wanted.entry, "{case} row {at}");
        assert_eq!(
            (row.first, row.last),
            (wanted.first, wanted.last),
            "{case} row {at}"
        );
        assert_eq!(actual.url(at), wanted.entry.url, "{case} row {at}");
        assert_eq!(
            actual.position(&wanted.entry.url),
            Some(at),
            "{case} row {at}"
        );
    }
    assert!(actual.row(expected.rows.len()).is_none(), "{case}");
    assert_eq!(actual.position("https://unknown.example/"), None, "{case}");
    let days: Vec<String> = (0..expected.days.len())
        .map(|day| actual.day_label(day))
        .collect();
    assert_eq!(days, expected.days, "{case}");

    let sections = actual.sections();
    let stacked = expected.stacked(DAY_HEADER, ROW_HEIGHT);
    assert_eq!(sections.count(), expected.items.len(), "{case}");
    assert_eq!(sections.place(expected.items.len()), None, "{case}");
    for (index, (item, span)) in expected.items.iter().zip(&stacked).enumerate() {
        assert_eq!(sections.place(index), Some(*item), "{case} item {index}");
        let row = sections.row(index);
        assert_eq!((row.top, row.height), *span, "{case} item {index}");
        assert_eq!(
            sections.find(&item.key()),
            Some(index),
            "{case} item {index}"
        );
    }
    let total = stacked.last().map_or(0.0, |(top, height)| top + height);
    assert_eq!(sections.total(), total, "{case}");
}

struct Open {
    history: Arc<History>,
    index: HistoryIndex,
    layout: HistoryLayout,
}

impl Open {
    fn new(history: History) -> Self {
        let mut open = Open {
            history: Arc::new(history),
            index: HistoryIndex::default(),
            layout: HistoryLayout::default(),
        };
        open.refresh("", NOW, "opened");
        open
    }

    fn refresh(&mut self, query: &str, now: i64, case: &str) {
        self.index
            .refresh(&mut self.layout, Some(&self.history), query, now);
        assert_same(&self.layout, &reference_of(&self.history, query, now), case);
    }
}

#[test]
fn every_short_run_of_edits_around_midnight_lays_out_like_a_full_pass() {
    let midnight = reference::day_start(NOW);
    let times = [midnight - 1, midnight, midnight + 1, NOW];
    let edits = 3 * times.len() + 4;
    let start = History::from_entries([entry(&page(0), midnight - 1), entry(&page(1), midnight)]);
    for run in 0..edits.pow(4) {
        let mut open = Open::new(start.clone());
        let mut rest = run;
        for _ in 0..4 {
            let edit = rest % edits;
            rest /= edits;
            let history = Arc::make_mut(&mut open.history);
            match edit {
                12 | 13 => {
                    history.remove(&page(edit - 12));
                }
                14 => {
                    history.remove_between(midnight, midnight + 2);
                }
                15 => {
                    history.set_title(&page(0), "Renamed");
                }
                _ => history.upsert(entry(&page(edit / 4), times[edit % 4])),
            }
            open.refresh("", NOW, &format!("run {run}"));
        }
    }
}

#[test]
fn a_full_history_that_drops_its_oldest_page_keeps_its_order() {
    let full = state::history::MAX_ENTRIES;
    let pages = (0..full).map(|at| entry(&page(at), NOW - at as i64 / 2 * HOUR));
    let mut open = Open::new(History::from_entries(pages));
    let mut steps = Steps(7);
    for step in 0..6 {
        let now = NOW + step * HOUR;
        let revisit = page(steps.below(full));
        let url = [revisit, format!("https://new{step}.example/")][step as usize % 2].clone();
        let before = open.history.slots();
        Arc::make_mut(&mut open.history).record_visit(&url, "Again", None, now);
        assert!(open.history.slots() >= before);
        open.refresh("", now, &format!("step {step}"));
    }
    assert_eq!(open.history.len(), full);
}

#[test]
fn days_split_like_a_walk_over_every_visit_whatever_the_clock_does() {
    let mut steps = Steps(3);
    let mut visits = Vec::new();
    for day in 0..4_000 {
        let start = reference::day_start(NOW - day * 86_400_000);
        let end = reference::next_day_start(start);
        let inside = start + steps.below(86_400_000) as i64;
        visits.extend([start - 1, start, start, inside, end - HOUR, end - 1, end]);
    }
    let entries = visits
        .iter()
        .enumerate()
        .map(|(at, &ms)| entry(&page(at), ms));
    Open::new(History::from_entries(entries));
}

#[test]
fn today_becomes_yesterday_at_the_next_refresh_after_midnight() {
    let midnight = reference::next_day_start(reference::day_start(NOW));
    let mut open = Open::new(History::from_entries([entry(&page(0), midnight - 5)]));
    open.refresh("", midnight - 1, "before midnight");
    assert!(open.layout.day_label(0).starts_with("Today"));
    open.refresh("", midnight, "at midnight");
    assert!(open.layout.day_label(0).starts_with("Yesterday"));
    Arc::make_mut(&mut open.history).record_visit(&page(1), "", None, midnight);
    open.refresh("", midnight, "a visit on the new day");
    assert!(open.layout.day_label(0).starts_with("Today"));
    open.refresh("", midnight - 2 * HOUR, "the clock went back");
}

#[test]
fn selection_and_keys_move_like_they_did_over_a_list_of_urls() {
    for seed in 1..=40u64 {
        let mut steps = Steps(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut now = NOW;
        let start = (0..12).map(|at| entry(&page(at), now - at as i64 / 2 * 5 * HOUR));
        let mut open = Open::new(History::from_entries(start));
        let mut query = "";
        let mut s = RowSelection::default();
        for step in 0..150 {
            let urls = reference_of(&open.history, query, now).urls();
            let url = page(steps.below(14));
            let rows = &open.layout;
            let shift = steps.below(2) == 0;
            let (next, expected) = match steps.below(9) {
                0 | 1 => (
                    toggled_row(rows, &s, &url, shift),
                    toggled_row(&urls, &s, &url, shift),
                ),
                2 => (
                    moved_cursor(rows, &s, 1, shift),
                    moved_cursor(&urls, &s, 1, shift),
                ),
                3 => (
                    moved_cursor(rows, &s, -1, shift),
                    moved_cursor(&urls, &s, -1, shift),
                ),
                4 => (toggled_cursor(rows, &s), toggled_cursor(&urls, &s)),
                5 if shift => (all_rows(rows, &s), all_rows(&urls, &s)),
                6 => {
                    query = ["", "page1", "page"][steps.below(3)];
                    open.refresh(query, now, &format!("seed {seed} step {step}"));
                    let urls = reference_of(&open.history, query, now).urls();
                    let mut expected = reference::shown_rows(&urls, &s);
                    expected.anchor = None;
                    (searched_rows(&open.layout, &s), expected)
                }
                _ => {
                    now += HOUR * steps.below(3) as i64;
                    let history = Arc::make_mut(&mut open.history);
                    if shift {
                        history.record_visit(&url, "Page", None, now);
                    } else {
                        history.remove(&url);
                    }
                    open.refresh(query, now, &format!("seed {seed} step {step}"));
                    let urls = reference_of(&open.history, query, now).urls();
                    (
                        shown_rows(&open.layout, &s),
                        reference::shown_rows(&urls, &s),
                    )
                }
            };
            assert_eq!(next, expected, "seed {seed} step {step}");
            let urls = reference_of(&open.history, query, now).urls();
            if let Some(cursor) = &next.cursor {
                assert_eq!(open.layout.position(cursor), urls.position(cursor));
            }
            s = next;
        }
    }
}

#[test]
fn only_the_address_a_page_has_now_finds_its_row() {
    let (bare, slash) = ("https://a.example", "https://a.example/");
    let mut open = Open::new(History::from_entries([entry(bare, NOW - 1)]));
    assert_eq!(open.layout.position(slash), None);
    let checked = toggled_row(&open.layout, &RowSelection::default(), bare, false);
    Arc::make_mut(&mut open.history).record_visit(slash, "Page", None, NOW);
    open.refresh("", NOW, "the same page under its other address");
    assert_eq!(open.layout.len(), 1);
    for gone in [bare, "https://a.example/#top"] {
        assert_eq!(open.layout.position(gone), None, "{gone}");
    }
    let shown = shown_rows(&open.layout, &checked);
    assert_eq!(shown, RowSelection::default());
}
