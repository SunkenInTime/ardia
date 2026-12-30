use std::collections::{BTreeSet, HashSet};
use std::ops::Deref;
use std::rc::Rc;
use std::sync::Arc;

use chrono::{Datelike, Local, LocalResult, NaiveDate, TimeZone, Timelike};
use state::history::{History, HistoryEntry, SharedEntry};
use state::omnibox::url::{app_url_origin, display_host, display_url, host_of};

pub use super::history_layout::HistoryLayout;
use super::history_layout::Visit;

pub const ROW_HEIGHT: f32 = 38.0;
pub const DAY_HEADER: f32 = 44.0;
pub const MANY_LINKS: usize = 15;

const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

pub(super) fn local_date(ms: i64) -> Option<NaiveDate> {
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

pub(super) fn next_day_start(start: i64) -> i64 {
    let Some(next) = local_date(start).and_then(|date| date.succ_opt()) else {
        return start + 86_400_000;
    };
    next.and_hms_opt(0, 0, 0)
        .and_then(|midnight| Local.from_local_datetime(&midnight).earliest())
        .map_or(start + 86_400_000, |at| at.timestamp_millis())
}

pub(super) fn day_label(start: i64, date: Option<NaiveDate>, near: [i64; 2]) -> String {
    let Some(date) = date else {
        return String::new();
    };
    let full = format!(
        "{}, {} {}, {}",
        DAYS[date.weekday().num_days_from_sunday() as usize],
        MONTHS[date.month0() as usize],
        date.day(),
        date.year()
    );
    if start == near[0] {
        format!("Today – {full}")
    } else if start == near[1] {
        format!("Yesterday – {full}")
    } else {
        full
    }
}

pub fn time_label(ms: i64) -> String {
    let at = match Local.timestamp_millis_opt(ms) {
        LocalResult::Single(at) | LocalResult::Ambiguous(at, _) => at,
        LocalResult::None => return String::new(),
    };
    let hour = at.hour();
    let twelve = if hour % 12 == 0 { 12 } else { hour % 12 };
    let half = if hour < 12 { "AM" } else { "PM" };
    format!("{twelve}:{:02} {half}", at.minute())
}

pub fn host_label(url: &str) -> String {
    if let Some(origin) = app_url_origin(url) {
        return origin;
    }
    let host = display_host(&host_of(url));
    if host.is_empty() {
        url.to_owned()
    } else {
        host
    }
}

pub fn query_words(query: &str) -> Vec<String> {
    query
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

fn contains_ignore_ascii_case(haystack: &str, needle_lower_ascii: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle_lower_ascii.as_bytes();
    let Some((&first, rest)) = n.split_first() else {
        return true;
    };
    let Some(limit) = h.len().checked_sub(n.len()) else {
        return false;
    };
    let first_upper = first.to_ascii_uppercase();
    let mut i = 0;
    while i <= limit {
        let b = h[i];
        if b == first || b == first_upper {
            let mut matched = true;
            let mut j = 0;
            while j < rest.len() {
                if h[i + 1 + j].to_ascii_lowercase() != rest[j] {
                    matched = false;
                    break;
                }
                j += 1;
            }
            if matched {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn push_lowercase(text: &str, buf: &mut String) {
    if text.is_ascii() {
        let start = buf.len();
        buf.push_str(text);
        buf[start..].make_ascii_lowercase();
    } else {
        buf.push_str(&text.to_lowercase());
    }
}

fn field_matches_word(
    field: &str,
    word: &str,
    word_ascii: bool,
    check_punycode: bool,
    scratch: &mut String,
) -> bool {
    if word_ascii && field.is_ascii() {
        if contains_ignore_ascii_case(field, word) {
            return true;
        }
    } else {
        scratch.clear();
        push_lowercase(field, scratch);
        if scratch.contains(word) {
            return true;
        }
    }
    if check_punycode && contains_ignore_ascii_case(field, "xn--") {
        let displayed = display_url(field);
        if word_ascii && displayed.is_ascii() {
            if contains_ignore_ascii_case(&displayed, word) {
                return true;
            }
        } else {
            scratch.clear();
            push_lowercase(&displayed, scratch);
            if scratch.contains(word) {
                return true;
            }
        }
    }
    false
}

fn matches_words(
    words: &[(String, bool)],
    fields: &[&str],
    check_punycode: bool,
    scratch: &mut String,
) -> bool {
    words.iter().all(|(word, word_ascii)| {
        fields
            .iter()
            .any(|field| field_matches_word(field, word, *word_ascii, check_punycode, scratch))
    })
}

pub fn search_text(fields: &[&str]) -> String {
    let cap = fields.iter().map(|field| field.len() + 1).sum();
    let mut out = String::with_capacity(cap);
    for (index, field) in fields.iter().enumerate() {
        if index > 0 {
            out.push(' ');
        }
        push_lowercase(field, &mut out);
        if contains_ignore_ascii_case(field, "xn--") {
            out.push(' ');
            let displayed = display_url(field);
            push_lowercase(&displayed, &mut out);
        }
    }
    out
}

type SearchWords = Vec<(String, bool)>;

fn search_words(query: &str) -> SearchWords {
    query_words(query)
        .into_iter()
        .map(|word| {
            let ascii = word.is_ascii();
            (word, ascii)
        })
        .collect()
}

pub fn matches_query(query: &str, fields: &[&str]) -> bool {
    let words = search_words(query);
    let mut scratch = String::new();
    matches_words(&words, fields, true, &mut scratch)
}

#[derive(Clone, Debug, PartialEq)]
pub struct HistoryRow {
    pub entry: SharedEntry,
    pub first: bool,
    pub last: bool,
}

impl Deref for HistoryRow {
    type Target = HistoryEntry;

    fn deref(&self) -> &HistoryEntry {
        &self.entry
    }
}

#[derive(Clone, Default)]
pub struct HistoryIndex {
    history: Option<Arc<History>>,
    order: Rc<Vec<Visit>>,
    has_punycode: bool,
    found: Option<(SearchWords, Rc<Vec<Visit>>)>,
}

impl HistoryIndex {
    pub fn matches(&self, history: Option<&Arc<History>>) -> bool {
        match (&self.history, history) {
            (Some(cached), Some(incoming)) => Arc::ptr_eq(cached, incoming),
            (None, None) => true,
            _ => false,
        }
    }

    fn sync(&mut self, history: Option<&Arc<History>>) {
        if self.matches(history) {
            return;
        }
        self.found = None;
        super::history_index::sync_order(
            &mut self.history,
            Rc::make_mut(&mut self.order),
            &mut self.has_punycode,
            history,
        );
    }

    pub fn refresh(
        &mut self,
        shown: &mut HistoryLayout,
        history: Option<&Arc<History>>,
        query: &str,
        now: i64,
    ) {
        *shown = HistoryLayout::default();
        self.sync(history);
        *shown = self.layout(query, now);
    }

    fn layout(&mut self, query: &str, now: i64) -> HistoryLayout {
        let Some(history) = &self.history else {
            return HistoryLayout::default();
        };
        let words = search_words(query);
        if words.is_empty() {
            return HistoryLayout::new(history, &self.order, now);
        }
        let narrowed = self.found.take().filter(|(old, _)| {
            let mut pairs = old.iter().zip(&words);
            old.len() <= words.len() && pairs.all(|((old, _), (word, _))| word.contains(old))
        });
        let searched = narrowed.as_ref().map_or(&self.order, |(_, visits)| visits);
        let mut scratch = String::new();
        let found = searched.iter().copied().filter(|&(_, slot)| {
            history.entry_at(slot).is_some_and(|entry| {
                let fields = [entry.title.as_str(), &entry.url];
                matches_words(&words, &fields, self.has_punycode, &mut scratch)
            })
        });
        let visits = Rc::new(found.collect());
        let layout = HistoryLayout::new(history, &visits, now);
        self.found = Some((words, visits));
        layout
    }
}

pub trait RowUrls {
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn url(&self, at: usize) -> &str;
    fn position(&self, url: &str) -> Option<usize>;
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowSelection {
    pub selected: BTreeSet<String>,
    pub anchor: Option<String>,
    pub cursor: Option<String>,
}

fn index_of(urls: &impl RowUrls, url: &str) -> Option<usize> {
    urls.position(url)
}

fn range_of(urls: &impl RowUrls, from: usize, to: usize) -> impl Iterator<Item = &str> {
    (from.min(to)..=from.max(to)).map(|at| urls.url(at))
}

fn moved_range(urls: &impl RowUrls, s: &RowSelection, anchor: &str, to: usize) -> RowSelection {
    let from = index_of(urls, anchor).unwrap_or(to);
    let end = s
        .cursor
        .as_deref()
        .and_then(|cursor| index_of(urls, cursor))
        .unwrap_or(from);
    let mut selected = s.selected.clone();
    for url in range_of(urls, from, end) {
        selected.remove(url);
    }
    for url in range_of(urls, from, to) {
        selected.insert(url.to_owned());
    }
    RowSelection {
        selected,
        anchor: Some(anchor.to_owned()),
        cursor: Some(urls.url(to).to_owned()),
    }
}

pub fn toggled_row(urls: &impl RowUrls, s: &RowSelection, url: &str, shift: bool) -> RowSelection {
    let to = index_of(urls, url);
    if shift
        && let (Some(anchor), Some(to)) = (
            s.anchor.as_deref().filter(|a| index_of(urls, a).is_some()),
            to,
        )
    {
        return moved_range(urls, s, anchor, to);
    }
    let mut selected = s.selected.clone();
    if !selected.remove(url) {
        selected.insert(url.to_owned());
    }
    let anchor = (!selected.is_empty()).then(|| url.to_owned());
    RowSelection {
        selected,
        anchor,
        cursor: Some(url.to_owned()),
    }
}

pub fn moved_cursor(
    urls: &impl RowUrls,
    s: &RowSelection,
    step: i32,
    extend: bool,
) -> RowSelection {
    if urls.is_empty() {
        return s.clone();
    }
    let at = s
        .cursor
        .as_deref()
        .and_then(|cursor| index_of(urls, cursor));
    let index = match at {
        None if step > 0 => 0,
        None => urls.len() - 1,
        Some(at) => (at as i64 + i64::from(step)).clamp(0, urls.len() as i64 - 1) as usize,
    };
    let cursor = urls.url(index).to_owned();
    if !extend {
        return RowSelection {
            selected: s.selected.clone(),
            anchor: Some(cursor.clone()),
            cursor: Some(cursor),
        };
    }
    let anchor = s
        .anchor
        .clone()
        .filter(|anchor| index_of(urls, anchor).is_some())
        .or_else(|| at.map(|at| urls.url(at).to_owned()))
        .unwrap_or_else(|| cursor.clone());
    let base = if Some(&anchor) == s.anchor.as_ref() {
        s.clone()
    } else {
        RowSelection {
            cursor: Some(anchor.clone()),
            ..s.clone()
        }
    };
    moved_range(urls, &base, &anchor, index)
}

pub fn toggled_cursor(urls: &impl RowUrls, s: &RowSelection) -> RowSelection {
    match s.cursor.as_deref().filter(|c| index_of(urls, c).is_some()) {
        Some(cursor) => toggled_row(urls, s, cursor, false),
        None => s.clone(),
    }
}

pub fn all_rows(urls: &impl RowUrls, s: &RowSelection) -> RowSelection {
    RowSelection {
        selected: (0..urls.len()).map(|at| urls.url(at).to_owned()).collect(),
        ..s.clone()
    }
}

pub fn shown_rows(urls: &impl RowUrls, s: &RowSelection) -> RowSelection {
    let shown = |url: &String| index_of(urls, url).is_some();
    RowSelection {
        selected: s
            .selected
            .iter()
            .filter(|url| shown(url))
            .cloned()
            .collect(),
        anchor: s.anchor.clone().filter(shown),
        cursor: s.cursor.clone().filter(shown),
    }
}

pub fn without_rows<S: AsRef<str>>(s: &RowSelection, urls: &[S]) -> RowSelection {
    if s.selected.is_empty() || urls.is_empty() {
        return s.clone();
    }
    let removed: HashSet<&str> = urls.iter().map(AsRef::as_ref).collect();
    let selected: BTreeSet<String> = s
        .selected
        .iter()
        .filter(|url| !removed.contains(url.as_str()))
        .cloned()
        .collect();
    let anchor = s
        .anchor
        .clone()
        .filter(|url| !selected.is_empty() && !removed.contains(url.as_str()));
    RowSelection {
        selected,
        anchor,
        cursor: s.cursor.clone(),
    }
}

pub fn cleared(s: &RowSelection) -> RowSelection {
    RowSelection {
        selected: BTreeSet::new(),
        anchor: None,
        cursor: s.cursor.clone(),
    }
}

pub fn searched_rows(urls: &impl RowUrls, s: &RowSelection) -> RowSelection {
    RowSelection {
        anchor: None,
        ..shown_rows(urls, s)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowMenuItem {
    OpenInNewTab,
    OpenInSplitView,
    OpenInNewWindow,
    OpenInIncognitoWindow,
    OpenAllInNewTabs,
    OpenAllInNewWindow,
    OpenAllInIncognitoWindow,
    CopyLink,
    CopyLinkAsMarkdown,
    MoreFromThisSite,
    Remove,
}

pub fn history_row_menu(count: usize, alternate: bool) -> Vec<Vec<(RowMenuItem, String)>> {
    let copy = if alternate {
        (
            RowMenuItem::CopyLinkAsMarkdown,
            if count == 1 {
                "Copy Link as Markdown".to_owned()
            } else {
                format!("Copy {count} Links as Markdown")
            },
        )
    } else {
        (
            RowMenuItem::CopyLink,
            if count == 1 {
                "Copy Link".to_owned()
            } else {
                format!("Copy {count} Links")
            },
        )
    };
    if count > 1 {
        return vec![
            vec![
                (
                    RowMenuItem::OpenAllInNewTabs,
                    format!("Open {count} in New Tabs"),
                ),
                (
                    RowMenuItem::OpenAllInNewWindow,
                    format!("Open {count} in New Window"),
                ),
                (
                    RowMenuItem::OpenAllInIncognitoWindow,
                    format!("Open {count} in Incognito Window"),
                ),
            ],
            vec![copy],
            vec![(
                RowMenuItem::Remove,
                format!("Remove {count} Pages from History…"),
            )],
        ];
    }
    vec![
        vec![
            (RowMenuItem::OpenInNewTab, "Open in New Tab".to_owned()),
            (
                RowMenuItem::OpenInSplitView,
                "Open in Split View".to_owned(),
            ),
            (RowMenuItem::OpenInNewWindow, "New Window".to_owned()),
            (
                RowMenuItem::OpenInIncognitoWindow,
                "Incognito Window".to_owned(),
            ),
        ],
        vec![
            copy,
            (
                RowMenuItem::MoreFromThisSite,
                "More from This Site".to_owned(),
            ),
        ],
        vec![(RowMenuItem::Remove, "Remove from History".to_owned())],
    ]
}

#[cfg(test)]
mod tests {
    use super::super::history_layout::reference::{
        day_label, entries_newest_first, layout_history,
    };
    use super::super::history_layout::tests::assert_same;
    use super::*;
    use crate::primitives::virtual_list::sections::Place;

    fn entry(url: &str, title: &str, at: i64) -> HistoryEntry {
        HistoryEntry {
            url: url.into(),
            title: title.into(),
            favicon: None,
            visits: 1,
            last_visit: at,
            visit_times: vec![at],
            earlier_visit: None,
        }
    }

    fn urls(list: &[&str]) -> Vec<String> {
        list.iter().map(|url| (*url).to_owned()).collect()
    }

    #[test]
    fn labels_read_like_the_old_app() {
        let noon = Local
            .with_ymd_and_hms(2026, 11, 26, 12, 5, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        assert_eq!(time_label(noon), "12:05 PM");
        let morning = noon - 3 * 3_600_000;
        assert_eq!(time_label(morning), "9:05 AM");
        let start = day_start(noon);
        assert_eq!(
            day_label(start, noon),
            "Today – Thursday, November 26, 2026"
        );
        let yesterday = day_start(start - 1);
        assert_eq!(
            day_label(yesterday, noon),
            "Yesterday – Wednesday, November 25, 2026"
        );
        assert_eq!(
            day_label(day_start(yesterday - 1), noon),
            "Tuesday, November 24, 2026"
        );
        assert_eq!(host_label("https://www.example.com/a"), "example.com");
        assert_eq!(host_label("ardia://settings/tabs"), "ardia://settings");
        assert_eq!(host_label("mailto:x"), "mailto:x");
    }

    #[test]
    fn rows_and_day_headers_are_listed_as_tall_as_they_draw() {
        use crate::primitives::virtual_list::SETTLE_SLOP;
        for percent in (80..=150).step_by(5) {
            let interface = percent as f32 / 100.0;
            crate::scale::set(interface);
            for step in 120..=360 {
                let display = step as f32 / 120.0;
                let listed = HistoryLayout::default().sections().drawn_on(display);
                for (height, listed) in [
                    (ROW_HEIGHT, listed.row_height),
                    (DAY_HEADER, listed.header_height),
                ] {
                    let drawn = crate::scale::snap_to_device(height * interface, display);
                    let off = (drawn / interface - listed).abs();
                    assert!(off <= SETTLE_SLOP, "{height} at {percent}% on {display}x");
                    if step % 30 == 0 {
                        assert_eq!(listed, height, "{percent}% on {display}x");
                    }
                }
            }
        }
        crate::scale::set(1.0);
    }

    #[test]
    fn history_groups_by_day_and_filters_every_word() {
        let noon = Local
            .with_ymd_and_hms(2026, 11, 26, 12, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        let list = [
            entry("https://a.example/", "Rust Book", noon),
            entry("https://b.example/", "GPUI notes", noon - 3_600_000),
            entry("https://c.example/", "Rust Blog", noon - 86_400_000),
        ];
        let history = Arc::new(History::from_entries(list));
        let mut index = HistoryIndex::default();
        let mut layout = HistoryLayout::default();
        index.refresh(&mut layout, Some(&history), "", noon);
        let sections = layout.sections();
        let order: Vec<_> = (0..6).map(|ix| sections.place(ix)).collect();
        let (header, row) = (|at| Some(Place::Header(at)), |at| Some(Place::Row(at)));
        assert_eq!(order, [header(0), row(0), row(1), header(1), row(2), None]);
        let edges = |at: usize| layout.row(at).map(|row| (row.first, row.last));
        assert_eq!(edges(0), Some((true, false)));
        assert_eq!(edges(1), Some((false, true)));
        assert_eq!(edges(2), Some((true, true)));
        index.refresh(&mut layout, Some(&history), "rust  BLOG", noon);
        assert_eq!((layout.len(), layout.url(0)), (1, "https://c.example/"));
        index.refresh(&mut layout, Some(&history), "nothing", noon);
        assert!(layout.is_empty());
    }

    #[test]
    fn selection_follows_clicks_shift_and_keys() {
        let all = urls(&["a", "b", "c", "d"]);
        let s = toggled_row(&all, &RowSelection::default(), "b", false);
        let s = toggled_row(&all, &s, "d", true);
        assert_eq!(s.selected, urls(&["b", "c", "d"]).into_iter().collect());
        let s = toggled_row(&all, &s, "c", true);
        assert_eq!(s.selected, urls(&["b", "c"]).into_iter().collect());
        let s = moved_cursor(&all, &RowSelection::default(), 1, false);
        assert_eq!(s.cursor.as_deref(), Some("a"));
        let s = moved_cursor(&all, &s, 1, true);
        assert_eq!(s.selected, urls(&["a", "b"]).into_iter().collect());
        let s = toggled_cursor(&all, &s);
        assert_eq!(s.selected, urls(&["a"]).into_iter().collect());
        let s = all_rows(&all, &s);
        assert_eq!(s.selected.len(), 4);
        let s = shown_rows(&urls(&["a", "c"]), &s);
        assert_eq!(s.selected, urls(&["a", "c"]).into_iter().collect());
        assert_eq!(s.cursor, None);
        let s = without_rows(&s, &urls(&["a"]));
        assert_eq!(s.selected, urls(&["c"]).into_iter().collect());
    }

    #[test]
    fn shift_ranges_grow_shrink_and_flip_around_the_anchor() {
        let all = urls(&["a", "b", "c", "d", "e", "f"]);
        let set = |list: &[&str]| -> BTreeSet<String> { urls(list).into_iter().collect() };
        let s = toggled_row(&all, &RowSelection::default(), "d", false);
        let s = toggled_row(&all, &s, "a", true);
        assert_eq!(s.selected, set(&["a", "b", "c", "d"]));
        assert_eq!(s.anchor.as_deref(), Some("d"));
        let s = toggled_row(&all, &s, "c", true);
        assert_eq!(s.selected, set(&["c", "d"]));
        let s = toggled_row(&all, &s, "f", true);
        assert_eq!(s.selected, set(&["d", "e", "f"]));
        assert_eq!(s.anchor.as_deref(), Some("d"));
        let s = toggled_row(&all, &s, "b", false);
        assert_eq!(s.anchor.as_deref(), Some("b"));
        let s = toggled_row(&all, &s, "a", true);
        assert_eq!(s.selected, set(&["a", "b", "d", "e", "f"]));
    }

    #[test]
    fn clearing_or_searching_forgets_the_anchor() {
        let all = urls(&["a", "b", "c", "d"]);
        let set = |list: &[&str]| -> BTreeSet<String> { urls(list).into_iter().collect() };
        let s = toggled_row(&all, &RowSelection::default(), "a", false);
        let s = cleared(&s);
        assert!(s.selected.is_empty());
        assert_eq!(s.anchor, None);
        assert_eq!(s.cursor.as_deref(), Some("a"));
        let s = toggled_row(&all, &s, "c", true);
        assert_eq!(s.selected, set(&["c"]));

        let s = toggled_row(&all, &RowSelection::default(), "a", false);
        let s = searched_rows(&urls(&["a", "c", "d"]), &s);
        assert_eq!(s.selected, set(&["a"]));
        assert_eq!(s.anchor, None);
        let s = toggled_row(&urls(&["a", "c", "d"]), &s, "d", true);
        assert_eq!(s.selected, set(&["a", "d"]));

        let s = toggled_row(&all, &RowSelection::default(), "b", false);
        let s = toggled_row(&all, &s, "c", true);
        let s = without_rows(&s, &urls(&["b"]));
        assert_eq!(s.selected, set(&["c"]));
        assert_eq!(s.anchor, None);
        let s = without_rows(&toggled_row(&all, &s, "d", false), &urls(&["c", "d"]));
        assert!(s.selected.is_empty());
        assert_eq!(s.anchor, None);
    }

    #[test]
    fn unchecking_the_last_row_forgets_the_anchor() {
        let all = urls(&["a", "b", "c", "d"]);
        let set = |list: &[&str]| -> BTreeSet<String> { urls(list).into_iter().collect() };
        let s = toggled_row(&all, &RowSelection::default(), "a", false);
        let s = toggled_row(&all, &s, "a", false);
        assert!(s.selected.is_empty());
        assert_eq!(s.anchor, None);
        assert_eq!(s.cursor.as_deref(), Some("a"));
        let s = toggled_row(&all, &s, "d", true);
        assert_eq!(s.selected, set(&["d"]));
        let s = toggled_cursor(
            &all,
            &toggled_row(&all, &RowSelection::default(), "b", false),
        );
        assert!(s.selected.is_empty());
        assert_eq!(s.anchor, None);
    }

    #[test]
    fn menus_match_the_old_app() {
        let one = history_row_menu(1, false);
        assert_eq!(one[0][0].1, "Open in New Tab");
        assert_eq!(one[1][1].1, "More from This Site");
        assert_eq!(one[2][0].1, "Remove from History");
        let many = history_row_menu(3, false);
        assert_eq!(many[0][0].1, "Open 3 in New Tabs");
        assert_eq!(many[1][0].1, "Copy 3 Links");
        assert_eq!(many[2][0].1, "Remove 3 Pages from History…");
        assert_eq!(history_row_menu(1, true)[1][0].1, "Copy Link as Markdown");
    }

    #[test]
    fn history_index_matches_layout_history_for_unicode_and_punycode() {
        let noon = Local
            .with_ymd_and_hms(2026, 11, 26, 12, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        let history = Arc::new(History::from_entries([
            entry("https://older.example/", "Older Docs", noon - 90_000_000),
            entry(
                "https://xn--mnchen-3ya.de/guide",
                "Travel Guide",
                noon - 10_000,
            ),
            entry("https://tr.example/", "İSTANBUL Notes", noon),
            entry("https://rust.example/", "Rust Book", noon - 5_000),
        ]));
        let mut index = HistoryIndex::default();
        assert!(!index.matches(Some(&history)));
        index.sync(Some(&history));
        assert!(index.matches(Some(&history)));

        let expected_entries = entries_newest_first(&history);
        for query in [
            "",
            "rust book",
            "münchen",
            "münchen guide",
            "xn--mnchen",
            "istanbul",
            "i",
            "nomatch",
        ] {
            let expected = layout_history(&expected_entries, query, noon);
            assert_same(&index.layout(query, noon), &expected, query);
        }
        assert_eq!(index.layout("münchen", noon).len(), 1);
        assert_eq!(index.layout("i\u{0307}stanbul", noon).len(), 1);
        assert!(matches_query("münchen", &["https://xn--mnchen-3ya.de/"]));
        assert!(matches_query("i", &["İSTANBUL"]));
    }

    fn edit(history: &mut Arc<History>, step: usize, clock: &mut i64) {
        const HOUR: i64 = 3_600_000;
        let pages = [
            ("https://a.example/", "Rust ΟΣ"),
            ("https://xn--mnchen-3ya.de/", "İstanbul"),
            ("https://b.example", ""),
        ];
        let (url, title) = pages[step % 3];
        let history = Arc::make_mut(history);
        match step / 3 {
            0 => history.record_visit(url, title, None, *clock),
            1 => {
                *clock += 13 * HOUR;
                history.record_visit(url, title, Some("icon"), *clock);
            }
            2 => {
                history.remove(url);
            }
            3 => history.upsert(entry(url, "ΟΣΑ synced", *clock - 30 * HOUR)),
            4 => {
                history.set_title(url, "Renamed");
            }
            5 => {
                history.remove_between(*clock - HOUR, *clock + 1);
            }
            6 => {
                let urls = (0..[3, 65, 600][step % 3]).map(|i| format!("https://sync.example/{i}"));
                urls.for_each(|url| history.upsert(entry(&url, "Rust", *clock - 20 * HOUR)));
            }
            7 => {
                let mut kept: Vec<HistoryEntry> = history.entries().cloned().collect();
                kept.reverse();
                *history = History::from_entries(kept);
            }
            _ => history.clear(),
        }
    }

    #[test]
    fn history_index_follows_random_edits_and_searches_like_a_full_pass() {
        const QUERIES: [&str; 13] = [
            "",
            "r",
            "ru",
            "rust",
            "rust ex",
            "exrust",
            "ο",
            "ΟΣ",
            "ΟΣΑ",
            "mün",
            "münchen",
            "i",
            "i\u{307}s",
        ];
        let full = state::history::MAX_ENTRIES;
        let runs = (1..=8u64).map(|seed| (seed, 0, 250, 25));
        for (seed, pages, steps, edits) in runs.chain([(9, full, 6, 21)]) {
            let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let mut below = |n: usize| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state % n as u64) as usize
            };
            let mut clock = 1_795_000_000_000;
            let page = |i| entry(&format!("https://old.example/{i}"), "Rust", i as i64 / 2);
            let mut history = Arc::new(History::from_entries((0..pages).map(page)));
            let mut index = HistoryIndex::default();
            for _ in 0..steps {
                for _ in 0..below(4) {
                    edit(&mut history, below(edits), &mut clock);
                }
                index.sync(Some(&history));
                let newest_first = entries_newest_first(&history);
                for _ in 0..3 {
                    let query = QUERIES[below(QUERIES.len())];
                    let expected = layout_history(&newest_first, query, clock);
                    let case = format!("{seed} {query:?}");
                    assert_same(&index.layout(query, clock), &expected, &case);
                }
            }
            assert!(pages == 0 || history.get("https://old.example/1").is_none());
        }
    }

    #[test]
    fn history_rows_share_the_stored_entries() {
        let page = |i: usize| entry(&format!("https://p{i}.example/"), "Rust", 1);
        let history = Arc::new(History::from_entries((0..99).map(page)));
        let mut index = HistoryIndex::default();
        index.sync(Some(&history));
        for query in ["", "ru"] {
            let layout = index.layout(query, 2);
            assert_eq!(layout.len(), 99);
            for row in (0..99).filter_map(|at| layout.row(at)) {
                assert!(std::ptr::eq(&*row.entry, history.get(&row.url).unwrap()));
            }
        }
    }

    #[test]
    fn a_longer_search_checks_only_the_earlier_matches() {
        let page = |i: usize| entry(&format!("https://p{i}.example/"), "Rust", 1);
        let mut history = Arc::new(History::from_entries((0..9).map(page)));
        let mut index = HistoryIndex::default();
        let mut rows_after = |before: &str, query: &str, visit: bool| {
            index.sync(Some(&history));
            index.layout(before, 2);
            Rc::make_mut(&mut index.found.as_mut().unwrap().1).truncate(4);
            if visit {
                Arc::make_mut(&mut history).record_visit("https://p1.example/", "", None, 2);
                index.sync(Some(&history));
            }
            index.layout(query, 2).len()
        };
        assert_eq!(rows_after("ru", "rus", false), 4);
        assert_eq!(rows_after("ru", "rust exa", false), 4);
        assert_eq!(rows_after("rus", "ru", false), 9);
        assert_eq!(rows_after("rust exa", "rust", false), 9);
        assert_eq!(rows_after("ru", "exa ru", false), 9);
        assert_eq!(rows_after("ru", "rus", true), 9);
    }

    #[test]
    fn greek_final_sigma_matches_history_and_downloads() {
        let noon = Local
            .with_ymd_and_hms(2026, 11, 26, 12, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        let history = Arc::new(History::from_entries([
            entry("https://el.example/os", "ΟΣ", noon),
            entry(
                "https://el.example/kosmos",
                "ΕΛΛΗΝΙΚΟΣ ΚΟΣΜΟΣ",
                noon - 1_000,
            ),
            entry("https://other.example/", "Other Page", noon - 2_000),
        ]));
        let mut index = HistoryIndex::default();
        index.sync(Some(&history));
        let expected_entries = entries_newest_first(&history);

        for (query, expected_urls) in [
            (
                "ΟΣ",
                vec!["https://el.example/os", "https://el.example/kosmos"],
            ),
            (
                "ος",
                vec!["https://el.example/os", "https://el.example/kosmos"],
            ),
            ("ΚΟΣΜΟΣ", vec!["https://el.example/kosmos"]),
            ("κοσμος", vec!["https://el.example/kosmos"]),
        ] {
            let expected = layout_history(&expected_entries, query, noon);
            assert_same(&index.layout(query, noon), &expected, query);
            assert_eq!(expected.urls(), urls(&expected_urls), "query={query:?}");
        }

        assert_eq!(search_text(&["ΟΣ"]), "ος");
        assert_eq!(search_text(&["ΚΟΣΜΟΣ"]), "κοσμος");
        assert!(matches_query(
            "ΟΣ",
            &["ΟΣ_2026.pdf", "https://el.example/download"]
        ));
        assert!(matches_query(
            "ος",
            &["ΟΣ_2026.pdf", "https://el.example/download"]
        ));
        assert!(matches_query(
            "ΚΟΣΜΟΣ",
            &["ΚΟΣΜΟΣ 2026.pdf", "https://el.example/download"]
        ));
        assert!(matches_query(
            "κοσμος",
            &["ΚΟΣΜΟΣ 2026.pdf", "https://el.example/download"]
        ));
    }

    #[test]
    fn shown_rows_and_without_rows_handle_hundred_thousand_selected_rows() {
        let page = |i: usize| {
            let url = format!("https://site{}.example/{i}", i % 200);
            let title = if i.is_multiple_of(2) { "Even" } else { "Odd" };
            entry(&url, title, 1_700_000_000_000 - i as i64)
        };
        let history = Arc::new(History::from_entries((0..100_000).map(page)));
        let mut index = HistoryIndex::default();
        index.sync(Some(&history));
        let rows = index.layout("", 2);
        let mut selected = moved_cursor(&rows, &RowSelection::default(), 1, false);
        assert_eq!(selected.cursor.as_deref(), Some(rows.url(0)));
        selected = all_rows(&rows, &selected);
        assert_eq!(selected.selected.len(), 100_000);

        let even = index.layout("even", 2);
        let kept = shown_rows(&even, &selected);
        assert_eq!(kept.selected.len(), 50_000);
        assert_eq!(kept.cursor.as_deref(), Some(rows.url(0)));

        let drop_half: Vec<String> = (0..even.len())
            .step_by(2)
            .map(|at| even.url(at).to_owned())
            .collect();
        let remaining = without_rows(&kept, &drop_half);
        assert_eq!(remaining.selected.len(), 25_000);
    }
}
