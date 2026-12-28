use crate::json;
use crate::model::Millis;
use crate::omnibox::suggest::PageRow;
use rows::Rows;
pub use rows::{SharedEntry, key as page_key, same_entry};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::ops::Range;

mod map;
mod rows;

pub use map::HistoryMap;

pub use ardia_browsing_core::history::MAX_VISIT_TIMES;

pub const MAX_ENTRIES: usize = 100_000;
const TOP_K_HEAP_MAX: usize = 256;

struct TopVisit<'a> {
    last_visit: Millis,
    idx: usize,
    entry: &'a HistoryEntry,
}

impl PartialEq for TopVisit<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.last_visit == other.last_visit && self.idx == other.idx
    }
}

impl Eq for TopVisit<'_> {}

impl PartialOrd for TopVisit<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for TopVisit<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .last_visit
            .cmp(&self.last_visit)
            .then_with(|| self.idx.cmp(&other.idx))
    }
}

fn contains_ascii_ci(haystack: &[u8], needle_lower: &[u8]) -> bool {
    let nlen = needle_lower.len();
    if nlen == 0 {
        return true;
    }
    if nlen > haystack.len() {
        return false;
    }
    let first = needle_lower[0];
    let tail = &needle_lower[1..];
    let end = haystack.len() - nlen;
    let mut pos = 0;
    if first.is_ascii_lowercase() {
        let upper = first - 32;
        while pos <= end {
            let Some(rel) = haystack[pos..=end]
                .iter()
                .position(|&b| b == first || b == upper)
            else {
                return false;
            };
            let at = pos + rel;
            if haystack[at + 1..at + nlen].eq_ignore_ascii_case(tail) {
                return true;
            }
            pos = at + 1;
        }
    } else {
        while pos <= end {
            let Some(rel) = haystack[pos..=end].iter().position(|&b| b == first) else {
                return false;
            };
            let at = pos + rel;
            if haystack[at + 1..at + nlen].eq_ignore_ascii_case(tail) {
                return true;
            }
            pos = at + 1;
        }
    }
    false
}

fn contains_ci(haystack: &str, needle_lower: &str, needle_is_ascii: bool) -> bool {
    if needle_is_ascii && haystack.is_ascii() {
        contains_ascii_ci(haystack.as_bytes(), needle_lower.as_bytes())
    } else {
        haystack.to_lowercase().contains(needle_lower)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub url: String,
    #[serde(default, deserialize_with = "json::lenient")]
    pub title: String,
    #[serde(default, deserialize_with = "json::lenient")]
    pub favicon: Option<String>,
    #[serde(default, deserialize_with = "json::lenient")]
    pub visits: u32,
    #[serde(default, deserialize_with = "json::millis")]
    pub last_visit: Millis,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "json::lenient"
    )]
    pub visit_times: Vec<Millis>,
}

impl HistoryEntry {
    fn without_visits(&self, gone: &Range<Millis>) -> Option<HistoryEntry> {
        let mut entry = self.clone();
        entry.visit_times.retain(|at| !gone.contains(at));
        let mut removed = self.visit_times.len() - entry.visit_times.len();
        if gone.contains(&self.last_visit) {
            entry.last_visit = *entry.visit_times.iter().max()?;
            removed += usize::from(!self.visit_times.contains(&self.last_visit));
        }
        let left = u32::try_from(entry.visit_times.len()).unwrap_or(u32::MAX);
        let removed = u32::try_from(removed).unwrap_or(u32::MAX);
        entry.visits = self.visits.saturating_sub(removed).max(left).max(1);
        Some(entry)
    }

    fn visited_in(&self, range: &Range<Millis>) -> bool {
        range.contains(&self.last_visit) || self.visit_times.iter().any(|at| range.contains(at))
    }

    pub fn row(&self) -> PageRow<'_> {
        PageRow {
            url: &self.url,
            title: &self.title,
            favicon: self.favicon.as_deref(),
            visits: self.visits,
            last_visit: self.last_visit,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    entries: Rows,
}

#[derive(Default)]
pub struct HistoryDelta<'a> {
    pub changed: Vec<&'a HistoryEntry>,
    pub removed: Vec<&'a str>,
}

impl History {
    pub fn from_entries(entries: impl IntoIterator<Item = HistoryEntry>) -> Self {
        let entries = entries.into_iter();
        let mut history = History {
            entries: Rows::with_capacity(entries.size_hint().0.min(MAX_ENTRIES)),
        };
        for entry in entries {
            history.entries.insert(entry);
        }
        history.trim();
        history
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, url: &str) -> Option<&HistoryEntry> {
        self.entries.get(url)
    }

    pub fn changed_since<'a>(&'a self, old: &'a History) -> Option<HistoryDelta<'a>> {
        self.entries.changed_since(&old.entries)
    }

    pub fn upsert(&mut self, entry: HistoryEntry) {
        self.entries.insert(entry);
        self.trim();
    }

    pub fn record_visit(&mut self, url: &str, title: &str, favicon: Option<&str>, at: Millis) {
        if url.is_empty() || crate::omnibox::url::is_javascript_url(url) {
            return;
        }
        let entry = if let Some(entry) = self.entries.get_mut_if(url, |_| true) {
            url.clone_into(&mut entry.url);
            entry
        } else {
            self.entries.insert(HistoryEntry {
                url: url.to_owned(),
                title: String::new(),
                favicon: None,
                visits: 0,
                last_visit: at,
                visit_times: Vec::new(),
            })
        };
        if !title.is_empty() {
            title.clone_into(&mut entry.title);
        }
        if favicon.is_some() {
            entry.favicon = favicon.map(str::to_owned);
        }
        entry.visits = entry.visits.saturating_add(1);
        entry.last_visit = entry.last_visit.max(at);
        entry.visit_times.push(at);
        let over = entry.visit_times.len().saturating_sub(MAX_VISIT_TIMES);
        entry.visit_times.drain(..over);
        self.trim();
    }

    pub fn set_title(&mut self, url: &str, title: &str) -> bool {
        let Some(entry) = self.entries.get_mut_if(url, |entry| entry.title != title) else {
            return false;
        };
        title.clone_into(&mut entry.title);
        true
    }

    pub fn update_visit_metadata(&mut self, url: &str, title: &str, favicon: Option<&str>) -> bool {
        let Some(entry) = self.entries.get_mut_if(url, |entry| {
            (!title.is_empty() && entry.title != title)
                || (favicon.is_some() && entry.favicon.as_deref() != favicon)
        }) else {
            return false;
        };
        if !title.is_empty() && entry.title != title {
            title.clone_into(&mut entry.title);
        }
        if favicon.is_some() && entry.favicon.as_deref() != favicon {
            entry.favicon = favicon.map(str::to_owned);
        }
        true
    }

    pub fn remove(&mut self, url: &str) -> bool {
        self.entries.remove(url)
    }

    pub fn remove_between(&mut self, from: Millis, to: Millis) -> usize {
        let before = self.len();
        let gone = from..to;
        let left: Vec<HistoryEntry> = self
            .entries()
            .filter(|entry| entry.visited_in(&gone))
            .filter_map(|entry| entry.without_visits(&gone))
            .collect();
        for entry in left {
            self.entries.insert(entry);
        }
        let keep = |entry: &HistoryEntry| !gone.contains(&entry.last_visit);
        if !self.entries().any(keep) {
            self.clear();
            return before;
        }
        self.entries.retain(keep);
        before - self.entries.len()
    }

    pub fn clear(&mut self) {
        self.entries = Rows::default();
    }

    fn trim(&mut self) {
        let len = self.entries.len();
        if len <= MAX_ENTRIES {
            return;
        }
        if len == MAX_ENTRIES + 1 {
            self.entries.remove_oldest();
            return;
        }
        let mut order: Vec<(Millis, usize)> = self
            .entries
            .values()
            .enumerate()
            .map(|(i, e)| (e.last_visit, i))
            .collect();
        let cmp = |(va, ia): &(Millis, usize), (vb, ib): &(Millis, usize)| {
            vb.cmp(va).then_with(|| ia.cmp(ib))
        };
        let (_, &mut (cut_visit, cut_idx), _) = order.select_nth_unstable_by(MAX_ENTRIES, cmp);
        let mut idx = 0usize;
        self.entries.retain(|e| {
            let i = idx;
            idx += 1;
            e.last_visit > cut_visit || (e.last_visit == cut_visit && i < cut_idx)
        });
    }

    pub fn entries(&self) -> impl Iterator<Item = &HistoryEntry> {
        self.entries.values()
    }

    pub fn slots(&self) -> usize {
        self.entries.slots()
    }

    pub fn slot_of(&self, url: &str) -> Option<usize> {
        self.entries.slot_of(url)
    }

    pub fn entry_at(&self, slot: usize) -> Option<&HistoryEntry> {
        self.entries.entry_at(slot)
    }

    pub fn share(&self, slot: usize) -> Option<SharedEntry> {
        self.entries.share(slot)
    }

    pub fn entries_with_slots(&self) -> impl Iterator<Item = (usize, &HistoryEntry)> {
        self.entries.entries_with_slots()
    }

    pub fn rows(&self) -> impl Iterator<Item = PageRow<'_>> {
        self.entries.values().map(HistoryEntry::row)
    }

    pub fn recent(&self, limit: usize) -> Vec<&HistoryEntry> {
        self.recent_matching(limit, |_| true)
    }

    pub fn search(&self, text: &str, limit: usize) -> Vec<&HistoryEntry> {
        let needle = text.trim().to_lowercase();
        if needle.is_empty() {
            return self.recent(limit);
        }
        let needle_is_ascii = needle.is_ascii();
        self.recent_matching(limit, |e| {
            contains_ci(&e.url, &needle, needle_is_ascii)
                || contains_ci(&e.title, &needle, needle_is_ascii)
        })
    }

    fn recent_matching(
        &self,
        limit: usize,
        matches: impl Fn(&HistoryEntry) -> bool,
    ) -> Vec<&HistoryEntry> {
        if limit == 0 || self.is_empty() {
            return Vec::new();
        }
        if limit <= TOP_K_HEAP_MAX {
            let mut heap: BinaryHeap<TopVisit<'_>> = BinaryHeap::with_capacity(limit);
            for (idx, entry) in self.entries.values().enumerate() {
                if heap.len() == limit
                    && heap
                        .peek()
                        .is_some_and(|worst| entry.last_visit <= worst.last_visit)
                {
                    continue;
                }
                if !matches(entry) {
                    continue;
                }
                if heap.len() < limit {
                    heap.push(TopVisit {
                        last_visit: entry.last_visit,
                        idx,
                        entry,
                    });
                } else if let Some(mut worst) = heap.peek_mut() {
                    *worst = TopVisit {
                        last_visit: entry.last_visit,
                        idx,
                        entry,
                    };
                }
            }
            return heap
                .into_sorted_vec()
                .into_iter()
                .map(|t| t.entry)
                .collect();
        }
        let mut found: Vec<(Millis, usize, &HistoryEntry)> = self
            .entries
            .values()
            .enumerate()
            .filter(|(_, e)| matches(e))
            .map(|(i, e)| (e.last_visit, i, e))
            .collect();
        let cmp = |(va, ia, _): &(Millis, usize, &HistoryEntry),
                   (vb, ib, _): &(Millis, usize, &HistoryEntry)| {
            vb.cmp(va).then_with(|| ia.cmp(ib))
        };
        if limit < found.len() {
            found.select_nth_unstable_by(limit, cmp);
            found.truncate(limit);
        }
        found.sort_unstable_by(cmp);
        found.into_iter().map(|(_, _, e)| e).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ardia_browsing_core::history::DAY_MS;

    const NOW: Millis = 1_795_656_501_578;

    #[test]
    fn visits_accumulate_per_page_and_keep_recent_times() {
        let mut history = History::default();
        for i in 0..60 {
            history.record_visit("https://a.example/x#frag", "A", None, NOW - i);
        }
        history.record_visit(
            "https://a.example/x",
            "",
            Some("https://a.example/f.ico"),
            NOW + 1,
        );
        let entry = history.get("https://a.example/x").unwrap();
        assert_eq!(entry.visits, 61);
        assert_eq!(entry.title, "A");
        assert_eq!(entry.visit_times.len(), MAX_VISIT_TIMES);
        assert_eq!(entry.last_visit, NOW + 1);
        assert_eq!(history.len(), 1);
        history.record_visit("javascript:alert(1)", "x", None, NOW);
        history.record_visit("", "x", None, NOW);
        assert_eq!(history.len(), 1);
    }

    #[test]
    fn metadata_updates_share_unchanged_rows_and_preserve_older_snapshots() {
        let mut history = History::default();
        let url = "https://example.org/";
        history.record_visit(url, "First", Some("one"), NOW);
        let before = history.clone();
        assert!(!history.update_visit_metadata(url, "", Some("one")));
        assert!(!history.update_visit_metadata(url, "First", None));
        assert!(std::ptr::eq(
            history.get(url).unwrap(),
            before.get(url).unwrap()
        ));
        assert!(history.update_visit_metadata(url, "Second", None));
        assert!(history.update_visit_metadata(url, "", Some("two")));
        let updated = history.get(url).unwrap();
        let original = before.get(url).unwrap();
        assert_eq!(updated.title, "Second");
        assert_eq!(updated.favicon.as_deref(), Some("two"));
        assert_eq!(original.title, "First");
        assert_eq!(original.favicon.as_deref(), Some("one"));
        assert_eq!(updated.visit_times, original.visit_times);
    }

    #[test]
    fn search_and_removal_by_time_find_the_right_entries() {
        let fresh = HistoryEntry {
            url: "a".into(),
            title: String::new(),
            favicon: None,
            visits: 5,
            last_visit: NOW,
            visit_times: vec![NOW],
        };
        let stale = HistoryEntry {
            last_visit: NOW - 200 * DAY_MS,
            visit_times: vec![NOW - 200 * DAY_MS],
            ..fresh.clone()
        };
        let mut history = History::from_entries([
            stale,
            HistoryEntry {
                url: "b".into(),
                ..fresh
            },
        ]);
        assert_eq!(history.search("B", 5).len(), 1);
        assert_eq!(
            history.remove_between(NOW - 300 * DAY_MS, NOW - 100 * DAY_MS),
            1
        );
        assert!(history.remove("b"));
        assert!(history.is_empty());
    }

    #[test]
    fn a_cleared_range_takes_only_its_own_visits() {
        let page = |url: &str, visit_times: Vec<Millis>, unlisted: u32| HistoryEntry {
            url: url.into(),
            title: "Kept".into(),
            favicon: Some("icon".into()),
            visits: visit_times.len() as u32 + unlisted,
            last_visit: visit_times.iter().copied().max().unwrap_or(9),
            visit_times,
        };
        for visited in 1..1_u32 << 5 {
            let times: Vec<Millis> = (1..=5).filter(|at| visited & 1 << (at - 1) != 0).collect();
            for (from, to) in (0..=6).flat_map(|from| (from..=7).map(move |to| (from, to))) {
                for unlisted in [0, 7] {
                    let before = page("https://a.example/", times.clone(), unlisted);
                    let other = page("https://other.example/", vec![9], 0);
                    let mut history = History::from_entries([before.clone(), other.clone()]);
                    let left: Vec<Millis> = times
                        .iter()
                        .copied()
                        .filter(|at| !(from..to).contains(at))
                        .collect();
                    let gone = usize::from(left.is_empty());
                    let case = format!("{times:?} without {from}..{to}");
                    assert_eq!(history.remove_between(from, to), gone, "{case}");
                    assert_eq!(history.get(&other.url), Some(&other), "{case}");
                    let expected = (gone == 0).then(|| page(&before.url, left, unlisted));
                    assert_eq!(history.get(&before.url), expected.as_ref(), "{case}");
                }
            }
        }
        let undated = page("https://undated.example/", Vec::new(), 3);
        let mut history = History::from_entries([undated.clone()]);
        assert_eq!(history.remove_between(1, 9), 0);
        assert_eq!(history.get(&undated.url), Some(&undated));
        assert_eq!(history.remove_between(9, 10), 1);
        assert!(history.is_empty());
        let mut history = History::default();
        history.record_visit("https://a.example/", "", None, 30);
        for _ in 0..MAX_VISIT_TIMES {
            history.record_visit("https://a.example/", "", None, 10);
        }
        assert_eq!(history.remove_between(30, 31), 0);
        let left = history.get("https://a.example/").unwrap();
        assert_eq!(left.visit_times, vec![10; MAX_VISIT_TIMES]);
        assert_eq!((left.visits, left.last_visit), (MAX_VISIT_TIMES as u32, 10));
    }
}
