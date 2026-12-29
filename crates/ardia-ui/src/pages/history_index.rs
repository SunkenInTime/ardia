use std::cmp::Reverse;
use std::sync::Arc;

use ardia_state::history::{History, HistoryEntry};

fn has_punycode(entry: &HistoryEntry) -> bool {
    entry
        .url
        .as_bytes()
        .windows(4)
        .any(|w| w.eq_ignore_ascii_case(b"xn--"))
        || entry
            .title
            .as_bytes()
            .windows(4)
            .any(|w| w.eq_ignore_ascii_case(b"xn--"))
}

fn order_key(entry: (i64, usize)) -> (Reverse<i64>, usize) {
    (Reverse(entry.0), entry.1)
}

pub(super) fn sync_order(
    cached: &mut Option<Arc<History>>,
    order: &mut Vec<(i64, usize)>,
    punycode: &mut bool,
    incoming: Option<&Arc<History>>,
) {
    let Some(incoming) = incoming else {
        *cached = None;
        order.clear();
        *punycode = false;
        return;
    };
    if let Some(prev) = cached.as_deref()
        && incoming.slots() >= prev.slots()
        && let Some(delta) = incoming.changed_since(prev)
        && delta.removed.is_empty()
        && apply_delta(prev, incoming, &delta.changed, order, punycode)
    {
        *cached = Some(Arc::clone(incoming));
        return;
    }
    *cached = Some(Arc::clone(incoming));
    order.clear();
    *punycode = false;
    order.reserve(incoming.len());
    for (slot, entry) in incoming.entries_with_slots() {
        if !*punycode && has_punycode(entry) {
            *punycode = true;
        }
        order.push((entry.last_visit, slot));
    }
    order.sort_by_key(|&k| order_key(k));
}

fn apply_delta(
    prev: &History,
    incoming: &History,
    changed: &[&HistoryEntry],
    order: &mut Vec<(i64, usize)>,
    punycode: &mut bool,
) -> bool {
    for entry in changed {
        let Some(slot) = incoming.slot_of(&entry.url) else {
            return false;
        };
        if !*punycode && has_punycode(entry) {
            *punycode = true;
        }
        let next_item = (entry.last_visit, slot);
        if let Some(old) = prev.entry_at(slot) {
            if old.last_visit == entry.last_visit {
                continue;
            }
            let old_key = order_key((old.last_visit, slot));
            let Ok(pos) = order.binary_search_by_key(&old_key, |&k| order_key(k)) else {
                return false;
            };
            order.remove(pos);
        }
        let target = order_key(next_item);
        let at = order.partition_point(|&k| order_key(k) < target);
        order.insert(at, next_item);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use ardia_state::history::HistoryEntry;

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

    #[test]
    fn incremental_history_index_matches_full_sort_across_visits_and_revisits() {
        let mut h = History::from_entries(
            (0..200).map(|i| entry(&format!("https://s{i}.example/"), "T", 1000 + i)),
        );
        let mut cached = None;
        let mut order = Vec::new();
        let mut puny = false;
        sync_order(
            &mut cached,
            &mut order,
            &mut puny,
            Some(&Arc::new(h.clone())),
        );
        assert!(!puny);

        h.record_visit("https://s5.example/", "Revisited", None, 5000);
        h.record_visit("https://xn--bcher-kva.example/", "IDN", None, 5001);
        h.set_title("https://s10.example/", "Renamed");
        let arc = Arc::new(h.clone());
        sync_order(&mut cached, &mut order, &mut puny, Some(&arc));
        assert!(puny);

        let mut full_cached = None;
        let mut full_order = Vec::new();
        let mut full_puny = false;
        sync_order(
            &mut full_cached,
            &mut full_order,
            &mut full_puny,
            Some(&arc),
        );
        assert_eq!(order, full_order);
        assert_eq!(puny, full_puny);
    }
}
