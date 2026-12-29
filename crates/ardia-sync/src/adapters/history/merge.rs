use std::collections::BTreeSet;

use ardia_state::history::{History, HistoryEntry, MAX_ENTRIES, earliest};
use ardia_state::sync_engine::IndexMap;

type Updates = IndexMap<String, Option<HistoryEntry>>;

fn merged_entry(now: &HistoryEntry, update: &HistoryEntry) -> HistoryEntry {
    let times: BTreeSet<i64> = now
        .visit_times
        .iter()
        .chain(update.visit_times.iter())
        .copied()
        .collect();
    let mut entry = HistoryEntry {
        url: now.url.clone(),
        title: if now.title.is_empty() {
            update.title.clone()
        } else {
            now.title.clone()
        },
        favicon: now.favicon.clone(),
        visits: now.visits.max(update.visits),
        last_visit: times.last().copied().unwrap_or(update.last_visit),
        visit_times: times.into_iter().collect(),
        earlier_visit: earliest([now.earlier_visit, update.earlier_visit]),
    };
    entry.keep_newest_visits();
    entry
}

pub(super) fn merged_history(current: &History, updates: &Updates) -> Option<History> {
    if current.len() + updates.len() > MAX_ENTRIES {
        let next = rebuilt(current, updates);
        return (next != *current).then_some(next);
    }
    let mut next = current.clone();
    let mut changed = false;
    let mut others = Vec::new();
    for (url, update) in updates {
        let same = current.get(url).filter(|entry| entry.url == *url);
        match (same, update) {
            (Some(_), None) => {
                next.remove(url);
                changed = true;
            }
            (Some(now), Some(update)) => {
                let merged = merged_entry(now, update);
                if merged != *now {
                    next.upsert(merged);
                    changed = true;
                }
            }
            (None, Some(update)) => others.push(update),
            (None, None) => {}
        }
    }
    for update in others {
        let older_kept = next
            .get(&update.url)
            .is_some_and(|kept| kept.last_visit < update.last_visit);
        if !older_kept {
            next.upsert(update.clone());
            changed = true;
        }
    }
    changed.then_some(next)
}

fn rebuilt(current: &History, updates: &Updates) -> History {
    let mut by_url: IndexMap<String, HistoryEntry> = current
        .entries()
        .filter(|entry| !matches!(updates.get(&entry.url), Some(None)))
        .map(|entry| (entry.url.clone(), entry.clone()))
        .collect();
    for (url, update) in updates {
        let Some(update) = update else { continue };
        let entry = by_url
            .get(url)
            .map_or_else(|| update.clone(), |now| merged_entry(now, update));
        by_url.insert(url.clone(), entry);
    }
    let mut list: Vec<HistoryEntry> = by_url.into_values().collect();
    list.sort_by_key(|entry| std::cmp::Reverse(entry.last_visit));
    History::from_entries(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Steps(u64);

    impl Steps {
        fn below(&mut self, limit: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % limit
        }

        fn entry(&mut self) -> HistoryEntry {
            let end = ["", "/", "#top", "/#top", "#/route", "/#/route", "?q=1"];
            let page = self.below(6);
            let end = end[self.below(end.len() as u64) as usize];
            let mut times: Vec<i64> = (0..=self.below(3)).map(|_| self.below(9) as i64).collect();
            times.sort_unstable();
            times.dedup();
            HistoryEntry {
                url: format!("https://p{page}.example{end}"),
                title: ["", "One", "Two"][self.below(3) as usize].to_owned(),
                favicon: None,
                visits: self.below(4) as u32,
                last_visit: times[times.len() - 1],
                visit_times: times,
                earlier_visit: (self.below(2) == 0).then(|| -(self.below(5) as i64)),
            }
        }
    }

    #[test]
    fn a_synced_copy_of_the_remembered_visit_is_cleared_once() {
        let url = "https://often.example/";
        let first = 1_750_000_000_000;
        let mut cleared = History::default();
        for visit in 0..=100 {
            cleared.record_visit(url, "", None, first + 10 * visit);
        }
        cleared.remove_between(first + 590, first + 1_001);
        let entry = cleared.get(url).unwrap();
        assert_eq!((entry.visits, entry.earlier_visit), (59, Some(first)));
        for (synced, admitted) in [(-2, true), (-1, false), (0, false), (1, false), (2, true)] {
            let key = format!("h:{url}");
            let value = serde_json::json!({ "t": "", "n": 1, "vt": [first + synced] });
            let visible = [(key.clone(), value)].into_iter().collect();
            let changed = [key].into_iter().collect();
            let plan = super::super::plan_apply(&cleared, &visible, &changed, first + 9_999);
            let plan = plan.expect("a valid record");
            assert_eq!(!plan.add.is_empty(), admitted, "{synced} ms apart");
            let mut history =
                merged_history(&cleared, &plan.updates).unwrap_or_else(|| cleared.clone());
            let listed = &history.get(url).unwrap().visit_times;
            assert_eq!(listed.contains(&(first + synced)), admitted);
            history.remove_between(first - 1, first + 2);
            let left = history.get(url).unwrap().visits;
            if !admitted {
                assert_eq!(left, 58, "{synced} ms apart");
            }
        }
    }

    #[test]
    fn a_merged_page_remembers_the_oldest_visit_it_drops() {
        let page = |times: std::ops::RangeInclusive<i64>, earlier_visit| HistoryEntry {
            url: "https://a.example/".into(),
            title: String::new(),
            favicon: None,
            visits: 40,
            last_visit: *times.end(),
            visit_times: times.collect(),
            earlier_visit,
        };
        for (now, update, earlier) in [
            (page(1..=40, None), page(41..=80, None), Some(1)),
            (page(41..=80, None), page(1..=40, Some(-5)), Some(-5)),
            (page(1..=20, Some(-5)), page(21..=40, Some(-9)), Some(-9)),
            (page(1..=20, None), page(21..=40, None), None),
        ] {
            let merged = merged_entry(&now, &update);
            assert_eq!(merged.earlier_visit, earlier);
            assert_eq!(merged.last_visit, now.last_visit.max(update.last_visit));
            assert_eq!(merged.visit_times.iter().max(), Some(&merged.last_visit));
        }
    }

    #[test]
    fn merging_the_updates_matches_rebuilding_the_history() {
        let mut clashes = 0;
        for seed in 1..=20_000u64 {
            let mut steps = Steps(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let rows: Vec<HistoryEntry> = (0..steps.below(9)).map(|_| steps.entry()).collect();
            let current = History::from_entries(rows);
            let mut updates = Updates::new();
            for _ in 0..steps.below(7) {
                let entry = steps.entry();
                let removes = steps.below(4) == 0;
                updates.insert(entry.url.clone(), (!removes).then_some(entry));
            }
            clashes += updates
                .keys()
                .filter(|url| current.get(url).is_some_and(|kept| kept.url != **url))
                .count();
            let full = rebuilt(&current, &updates);
            let merged = merged_history(&current, &updates);
            assert_eq!(merged.is_some(), full != current, "seed {seed}");
            assert!(merged.is_none_or(|merged| merged == full), "seed {seed}");
        }
        assert!(clashes > 1_000, "{clashes}");
    }

    #[test]
    fn one_remote_visit_shares_the_rows_it_did_not_touch() {
        let row = |i: i64| HistoryEntry {
            url: format!("https://site{i}.example/"),
            title: "Page".to_owned(),
            favicon: None,
            visits: 1,
            last_visit: i,
            visit_times: vec![i],
            earlier_visit: None,
        };
        let current = History::from_entries((0..5_000).map(row));
        let updates = Updates::from([(row(9_000).url, Some(row(9_000)))]);
        let next = merged_history(&current, &updates).unwrap();
        assert_eq!(next.len(), current.len() + 1);
        let delta = next.changed_since(&current).expect("an incremental change");
        drop(delta);
        assert!(std::ptr::eq(
            current.get("https://site7.example/").unwrap(),
            next.get("https://site7.example/").unwrap()
        ));
        if std::env::var_os("ARDIA_BULK_BENCH").is_some() {
            let current = History::from_entries((10_000..60_000).map(row));
            let start = std::time::Instant::now();
            let full = rebuilt(&current, &updates);
            let before = start.elapsed().as_secs_f64() * 1e3;
            let start = std::time::Instant::now();
            let merged = merged_history(&current, &updates).unwrap();
            let after = start.elapsed().as_secs_f64() * 1e3;
            assert_eq!(merged, full);
            println!("one remote visit into 50000 rows: {before:.2} ms, now {after:.3} ms");
        }
    }

    #[test]
    fn exhaustive_merge_state_space_and_capacity_boundary_match_rebuilt() {
        const URLS: [&str; 3] = [
            "https://a.example",
            "https://a.example/",
            "https://b.example/",
        ];
        let mk = |url: &str, t: i64, title: &str| HistoryEntry {
            url: url.to_owned(),
            title: title.to_owned(),
            favicon: None,
            visits: 1,
            last_visit: t,
            visit_times: vec![t],
            earlier_visit: None,
        };

        let mut cases = 0usize;
        let mut alias_clashes = 0usize;
        for c0 in 0..3u8 {
            for c1 in 0..3u8 {
                for c2 in 0..3u8 {
                    let mut rows = Vec::new();
                    for (idx, state) in [c0, c1, c2].into_iter().enumerate() {
                        match state {
                            1 => rows.push(mk(URLS[idx], 10, "")),
                            2 => rows.push(mk(URLS[idx], 20, "Cur")),
                            _ => {}
                        }
                    }
                    let current = History::from_entries(rows);
                    for u0 in 0..5u8 {
                        for u1 in 0..5u8 {
                            for u2 in 0..5u8 {
                                let mut updates = Updates::new();
                                for (idx, op) in [u0, u1, u2].into_iter().enumerate() {
                                    match op {
                                        1 => {
                                            updates.insert(URLS[idx].to_owned(), None);
                                        }
                                        2 => {
                                            updates.insert(
                                                URLS[idx].to_owned(),
                                                Some(mk(URLS[idx], 5, "Old")),
                                            );
                                        }
                                        3 => {
                                            updates.insert(
                                                URLS[idx].to_owned(),
                                                Some(mk(URLS[idx], 15, "Mid")),
                                            );
                                        }
                                        4 => {
                                            updates.insert(
                                                URLS[idx].to_owned(),
                                                Some(mk(URLS[idx], 25, "New")),
                                            );
                                        }
                                        _ => {}
                                    }
                                }
                                alias_clashes += updates
                                    .keys()
                                    .filter(|url| {
                                        current.get(url).is_some_and(|kept| kept.url != **url)
                                    })
                                    .count();
                                let full = rebuilt(&current, &updates);
                                let merged = merged_history(&current, &updates);
                                assert_eq!(
                                    merged.is_some(),
                                    full != current,
                                    "presence mismatch for current=({c0},{c1},{c2}) updates=({u0},{u1},{u2})"
                                );
                                assert!(
                                    merged.is_none_or(|m| m == full),
                                    "value mismatch for current=({c0},{c1},{c2}) updates=({u0},{u1},{u2})"
                                );
                                cases += 1;
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(cases, 27 * 125);
        assert!(alias_clashes > 0);

        let full_current = History::from_entries((0..MAX_ENTRIES).map(|i| {
            let t = (i as i64) + 1;
            mk(&format!("https://cap-{i}.example/"), t, "Cap")
        }));
        let boundary_updates = Updates::from([
            ("https://cap-0.example/".to_owned(), None),
            (
                "https://brand-new-cap.example/".to_owned(),
                Some(mk(
                    "https://brand-new-cap.example/",
                    (MAX_ENTRIES as i64) + 100,
                    "New",
                )),
            ),
        ]);
        let full = rebuilt(&full_current, &boundary_updates);
        let merged = merged_history(&full_current, &boundary_updates);
        assert_eq!(merged.is_some(), full != full_current);
        assert_eq!(merged.unwrap(), full);
    }
}
