use super::{Candidate, PageRow, SavedRow, SuggestionIndex};
use std::collections::HashSet;

fn take_slot(ranges: &mut Vec<std::ops::Range<usize>>, at: usize) -> bool {
    let Some(pos) = ranges.iter().position(|range| range.contains(&at)) else {
        return false;
    };
    let range = ranges.remove(pos);
    if at + 1 < range.end {
        ranges.insert(pos, at + 1..range.end);
    }
    if range.start < at {
        ranges.insert(pos, range.start..at);
    }
    true
}

impl SuggestionIndex {
    pub fn evict_history_row(&mut self, url: &str) -> Option<Option<String>> {
        let key = super::page_key(url);
        let &at = self.by_key.get(key.as_str())?;
        let old = self.pages.get_mut(at)?;
        let host = old.host_lower.as_str();
        let count = self.hosts.get_mut(host)?;
        let remaining = count.checked_sub(1)?;
        if old.bookmarked
            || self.redirect_keys.contains(key.as_str())
            || old.url.as_ref() != url
            || !take_slot(&mut self.history, at)
        {
            return None;
        }
        self.by_key.remove(key.as_str());
        self.visits_at.remove(super::with_root_slash(url).as_str());
        *count = remaining;
        let removed = if *count == 0 {
            self.hosts.remove(host);
            (!host.is_empty()).then(|| host.to_owned())
        } else {
            None
        };
        *old = Candidate::new("", "", None);
        self.vacant.push(at);
        Some(removed)
    }

    pub fn refresh_history_rows(&mut self, rows: &[PageRow<'_>]) -> Option<Vec<String>> {
        if self.order.is_some() || self.history.len() + self.suffix.len() > 256 {
            return None;
        }
        let mut pending = Vec::with_capacity(rows.len());
        let mut changed = HashSet::new();
        for row in rows {
            let saved = SavedRow::of(row);
            let key = saved.key();
            if !changed.insert(key.clone()) {
                return None;
            }
            let slash = saved.slash();
            let at = self.by_key.get(&key).copied();
            let mut c = Candidate::from_saved(&saved, row.last_visit, key);
            if let Some(i) = at {
                let old = self.pages.get(i)?;
                if old.url != saved.url
                    && (super::with_root_slash(&old.url) != slash.as_ref()
                        || old.last_visit > row.last_visit
                        || old.host_lower != c.host_lower)
                {
                    return None;
                }
                if old.bookmarked {
                    c.bookmarked = true;
                    if let Some(mark) = self
                        .duplicate_marks
                        .get(&c.key)
                        .or_else(|| self.marks_at.get(&slash))
                    {
                        c.merge_mark(&Candidate::from_saved(mark, 0, c.key.clone()), &slash);
                    }
                }
            }
            pending.push((at, c, slash, saved));
        }
        let mut new_hosts = Vec::new();
        for (at, c, slash, saved) in pending {
            if let Some(i) = at {
                if take_slot(&mut self.suffix, i) {
                    self.append_history(i);
                }
                self.filters.set(i, &c, false);
                *self.pages.get_mut(i)? = c;
            } else {
                if !c.host_lower.is_empty() && !self.hosts.contains_key(c.host_lower.as_str()) {
                    new_hosts.push(c.host_lower.clone());
                }
                let at = self.push(c);
                self.append_history(at);
            }
            self.visits_at.insert(slash, saved);
        }
        Some(new_hosts)
    }

    pub fn refresh_redirect_rows(
        &mut self,
        old_rows: &[PageRow<'_>],
        new_rows: &[PageRow<'_>],
    ) -> Option<()> {
        if self.order.is_some() || self.history.len() + self.suffix.len() > 256 {
            return None;
        }
        let same_row = |a: &PageRow<'_>, b: &PageRow<'_>| {
            a.url == b.url
                && a.title == b.title
                && a.favicon == b.favicon
                && a.visits == b.visits
                && a.last_visit == b.last_visit
        };
        let old_by_url: std::collections::HashMap<&str, &PageRow<'_>> =
            old_rows.iter().map(|r| (r.url, r)).collect();
        let new_urls: HashSet<&str> = new_rows.iter().map(|r| r.url).collect();
        if old_rows.iter().any(|r| !new_urls.contains(r.url)) {
            return None;
        }
        let changed: Vec<&PageRow<'_>> = new_rows
            .iter()
            .filter(|r| !old_by_url.get(r.url).is_some_and(|old| same_row(old, r)))
            .collect();
        let reordered = old_rows
            .iter()
            .map(|row| row.url)
            .ne(new_rows.iter().map(|row| row.url));
        if changed.is_empty() && !reordered {
            return Some(());
        }
        let keys: indexmap::IndexSet<_> = new_rows
            .iter()
            .map(|row| super::page_key(row.url))
            .collect();
        if keys.len() != new_rows.len() {
            return None;
        }
        let mut pending = Vec::with_capacity(changed.len());
        for row in changed {
            let saved = SavedRow::of(row);
            let key = saved.key();
            let slash = saved.slash();
            let at = self.by_key.get(&key).copied();
            let in_history = at.is_some_and(|i| self.history.iter().any(|r| r.contains(&i)));
            if in_history {
                let i = at?;
                if old_by_url.contains_key(row.url)
                    && self.pages.get(i)?.url.as_ref() != row.url
                    && self.visits_at.contains_key(&slash)
                {
                    return None;
                }
                pending.push((at, true, None, key, slash, saved));
                continue;
            }
            let mut c = Candidate::from_saved(&saved, row.last_visit, key.clone());
            if let Some(i) = at {
                let old = self.pages.get(i)?;
                if old.url != saved.url
                    && (super::with_root_slash(&old.url) != slash.as_ref()
                        || old.host_lower != c.host_lower)
                {
                    return None;
                }
                if old.bookmarked {
                    c.bookmarked = true;
                    if let Some(mark) = self
                        .duplicate_marks
                        .get(&c.key)
                        .or_else(|| self.marks_at.get(&slash))
                    {
                        c.merge_mark(&Candidate::from_saved(mark, 0, c.key.clone()), &slash);
                    }
                }
            }
            pending.push((at, false, Some(c), key, slash, saved));
        }
        let mut marks = Vec::new();
        if reordered {
            marks = std::mem::take(&mut self.suffix);
            for range in &mut marks {
                while range.start < range.end
                    && self
                        .pages
                        .get(range.start)
                        .is_some_and(|page| self.redirect_keys.contains(&page.key))
                {
                    range.start += 1;
                }
            }
            marks.retain(|range| !range.is_empty());
        }
        for (at, in_history, candidate, key, slash, saved) in pending {
            self.redirect_keys.insert(key);
            if in_history {
                self.visits_at.entry(slash).or_insert(saved);
                continue;
            }
            let c = candidate?;
            if let Some(i) = at {
                if c.bookmarked {
                    take_slot(&mut marks, i);
                }
                self.filters.set(i, &c, false);
                *self.pages.get_mut(i)? = c;
                self.visits_at.insert(slash, saved);
            } else {
                self.push(c);
                self.visits_at.entry(slash).or_insert(saved);
            }
        }
        if reordered {
            for key in keys {
                let at = *self.by_key.get(key.as_str())?;
                if !self.history.iter().any(|range| range.contains(&at)) {
                    self.append_suffix(at);
                }
            }
            self.suffix.extend(marks);
        }
        Some(())
    }

    fn append_history(&mut self, at: usize) {
        if let Some(last) = self.history.last_mut()
            && last.end == at
        {
            last.end += 1;
        } else {
            self.history.push(at..at + 1);
        }
    }

    fn append_suffix(&mut self, at: usize) {
        if let Some(last) = self.suffix.last_mut()
            && last.end == at
        {
            last.end += 1;
        } else {
            self.suffix.push(at..at + 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engines::built_in_engines;
    use crate::suggest::{SuggestOptions, build_suggestions};
    use proptest::prelude::*;

    fn row(url: &str) -> PageRow<'_> {
        PageRow {
            url,
            title: "Résumé Page",
            visits: 1,
            favicon: None,
            last_visit: 100,
        }
    }

    #[test]
    fn append_across_plane_boundary_preserves_suffix_and_rejects_mixed_batch() {
        let urls: Vec<_> = (0..66)
            .map(|n| format!("https://example.org/{n}"))
            .collect();
        let build = |count| {
            SuggestionIndex::build_with_redirects(
                urls.iter().take(count).map(|url| row(url)),
                [row("https://example.org/redirect")],
                [row("https://example.org/marked")],
            )
        };
        let mut index = build(62);
        assert!(
            index
                .refresh_history_rows(&urls[62..].iter().map(|url| row(url)).collect::<Vec<_>>())
                .is_some()
        );
        let full = build(66);
        assert_eq!(index, full);
        let engines = built_in_engines();
        let options = SuggestOptions::new(&engines[0], 101);
        for query in [
            "e",
            "64",
            "résumé 6",
            "p",
            "example page",
            "marked",
            "redirect",
        ] {
            assert_eq!(
                build_suggestions(query, &index, &[], &options),
                build_suggestions(query, &full, &[], &options)
            );
        }
        for invalid in ["https://example.org/67", "https://example.org/1#section"] {
            assert!(
                index
                    .refresh_history_rows(&[row("https://example.org/67"), row(invalid)])
                    .is_none()
            );
            assert_eq!(index, full);
        }
    }

    #[test]
    fn evictions_reuse_slots_without_changing_history_or_bookmark_order() {
        let [a, b, c, d, e, f] = [
            "https://a.test/",
            "https://b.test/",
            "https://c.test/",
            "https://d.test/",
            "https://e.test/",
            "https://f.test/",
        ]
        .map(row);
        let marks = [d, e];
        let mut index = SuggestionIndex::build([a, b, c], marks);
        assert_eq!(index.evict_history_row(b.url), Some(Some("b.test".into())));
        assert_eq!(index.refresh_history_rows(&[e]), Some(Vec::new()));
        assert_eq!(index, SuggestionIndex::build([a, c, e], marks));
        assert_eq!(index.evict_history_row(a.url), Some(Some("a.test".into())));
        assert_eq!(
            index.refresh_history_rows(&[f]),
            Some(vec!["f.test".into()])
        );
        let full = SuggestionIndex::build([c, e, f], marks);
        assert_eq!(index, full);
        assert_eq!(index.len(), full.len());
        assert_eq!(index.hosts, full.hosts);
        let engines = built_in_engines();
        let options = SuggestOptions::new(&engines[0], 101);
        for query in ["a", "e", "test", "f.", "résumé"] {
            assert_eq!(
                build_suggestions(query, &index, &[], &options),
                build_suggestions(query, &full, &[], &options)
            );
        }
    }

    proptest! {
        #[test]
        fn score_bounds_preserve_dense_matches_and_completions(
            visits in prop::collection::vec((0u32..100, 0i64..60, any::<bool>()), 12..80),
            limit in 1usize..8,
            prevent_inline in any::<bool>(),
        ) {
            let urls: Vec<_> = (0..visits.len()).map(|i| format!("https://site{i}.test/a")).collect();
            let rows = visits.iter().enumerate().map(|(i, &(visits, age, _))| PageRow {
                title: if i % 2 == 0 { "Site" } else { "A site" },
                visits,
                last_visit: (61 - age) * 86_400_000,
                ..row(&urls[i])
            });
            let marks = rows.clone().enumerate().filter_map(|(i, row)| visits[i].2.then_some(row));
            let index = SuggestionIndex::build(rows, marks);
            let mut full = index.clone();
            full.filters.max_boost.fill(u16::MAX);
            full.filters.most_used.fill(f32::INFINITY);
            let engines = built_in_engines();
            let mut options = SuggestOptions::new(&engines[0], 61 * 86_400_000);
            options.limit = limit;
            options.prevent_inline = prevent_inline;
            options.current_url = Some(&urls[1]);
            for q in ["s", "si", "site", "a s", "site1.test/"] {
                prop_assert_eq!(build_suggestions(q, &index, &[], &options), build_suggestions(q, &full, &[], &options));
            }
        }

        #[test]
        fn history_deltas_match_rebuilds(
            changes in prop::collection::vec((0usize..6, any::<bool>()), 1..24)
        ) {
            let urls = ["https://a.test", "https://a.test/", "https://b.test/page",
                "https://c.test/page", "https://new.test/a", "https://new.test/b"];
            let marks = [0, 2, 3, 2].map(|i| PageRow { title: "Saved", ..row(urls[i]) });
            let build = |history: &[PageRow<'static>]| SuggestionIndex::build_with_redirects(
                history.iter().copied(), [row("https://redirect.test/")], marks
            );
            let mut history = vec![row(urls[0])];
            let mut index = build(&history);
            let engines = built_in_engines();
            let options = SuggestOptions::new(&engines[0], 150);
            let mut new_host = true;
            for (step, (i, renamed)) in changes.into_iter().enumerate() {
                let visit = PageRow {
                    title: if renamed { "Updated" } else { "A Book" },
                    last_visit: 101 + step as i64,
                    ..row(urls[i])
                };
                if let Some(old) = history.iter_mut().find(|h| super::super::page_key(h.url) == super::super::page_key(visit.url)) {
                    *old = visit;
                } else {
                    history.push(visit);
                }
                let hosts = index.refresh_history_rows(&[visit]).unwrap();
                if new_host && i >= 4 {
                    prop_assert_eq!(hosts, ["new.test"]);
                    new_host = false;
                } else {
                    prop_assert!(hosts.is_empty());
                }
                let full = build(&history);
                prop_assert_eq!(&index, &full);
                prop_assert_eq!(&index.hosts, &full.hosts);
                for q in ["s", "saved", "updated", "a b", "test", "new", "a.test/"] {
                    prop_assert_eq!(build_suggestions(q, &index, &[], &options), build_suggestions(q, &full, &[], &options));
                }
            }
        }
    }

    #[test]
    fn redirect_deltas_match_full_rebuilds_across_history_and_bookmarks() {
        let history = [row("https://hist.test/"), row("https://both.test/")];
        let marks = [
            PageRow {
                title: "Marked",
                ..row("https://marked.test/")
            },
            PageRow {
                title: "BothMark",
                ..row("https://both.test/")
            },
        ];
        let build = |redirects: &[PageRow<'_>]| {
            SuggestionIndex::build_with_redirects(
                history.iter().copied(),
                redirects.iter().copied(),
                marks.iter().copied(),
            )
        };
        let mut redirects = vec![row("https://r0.test/")];
        let mut index = build(&redirects);
        let engines = built_in_engines();
        let options = SuggestOptions::new(&engines[0], 500);
        let steps = [
            PageRow {
                title: "Brand New",
                visits: 1,
                last_visit: 200,
                ..row("https://new-r.test/")
            },
            PageRow {
                title: "Marked Redirect",
                visits: 2,
                last_visit: 210,
                ..row("https://marked.test/")
            },
            PageRow {
                title: "In History",
                visits: 3,
                last_visit: 220,
                ..row("https://hist.test/")
            },
            PageRow {
                title: "Updated R0",
                visits: 5,
                last_visit: 230,
                ..row("https://r0.test/")
            },
        ];
        for step in steps {
            let prev = redirects.clone();
            if let Some(slot) = redirects.iter_mut().find(|r| r.url == step.url) {
                *slot = step;
            } else {
                redirects.push(step);
            }
            let full = build(&redirects);
            assert!(index.refresh_redirect_rows(&prev, &redirects).is_some());
            assert_eq!(index, full);
            for q in ["r", "new", "marked", "hist", "both", "updated"] {
                assert_eq!(
                    build_suggestions(q, &index, &[], &options),
                    build_suggestions(q, &full, &[], &options)
                );
            }
        }
    }

    #[test]
    fn bench_refresh_redirect_rows_50k() {
        if std::env::var_os("ARDIA_BULK_BENCH").is_none() {
            return;
        }
        let urls: Vec<String> = (0..50_000)
            .map(|i| format!("https://site-{i}.example/p/{i}"))
            .collect();
        let history: Vec<PageRow<'_>> = urls.iter().map(|u| row(u)).collect();
        let old_r = vec![row("https://gmail.com/")];
        let new_r = vec![row("https://gmail.com/"), row("https://docs.new/")];
        let mut index = SuggestionIndex::build_with_redirects(
            history.iter().copied(),
            old_r.iter().copied(),
            std::iter::empty(),
        );
        let t0 = std::time::Instant::now();
        let full = SuggestionIndex::build_with_redirects(
            history.iter().copied(),
            new_r.iter().copied(),
            std::iter::empty(),
        );
        let full_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let t1 = std::time::Instant::now();
        assert!(index.refresh_redirect_rows(&old_r, &new_r).is_some());
        let inc_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(index, full);
        eprintln!("BENCH #9 redirect refresh 50k (ms): full={full_ms:.2} incremental={inc_ms:.4}");
    }
}
