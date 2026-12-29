use super::*;
use crate::engines::built_in_engines;

fn words(alphabet: &[&str], longest: usize) -> Vec<String> {
    let mut all = vec![String::new()];
    let mut layer = vec![String::new()];
    for _ in 0..longest {
        layer = layer
            .iter()
            .flat_map(|word| alphabet.iter().map(move |letter| format!("{word}{letter}")))
            .collect();
        all.extend(layer.iter().cloned());
    }
    all
}

fn suggest_one(url: &str, typed: &str) -> SuggestionResult {
    let index = SuggestionIndex::build(
        vec![PageRow {
            url,
            title: "Page",
            favicon: None,
            visits: 3,
            last_visit: 1,
        }],
        vec![],
    );
    let engines = built_in_engines();
    build_suggestions(typed, &index, &[], &SuggestOptions::new(&engines[0], 10))
}

#[test]
fn a_slash_in_the_query_never_cuts_a_folder() {
    for (url, typed, completion, top) in [
        ("https://a.com?x=/y", "a", ".com", "https://a.com/"),
        ("http://ab.co?q/r/s", "ab", ".co", "http://ab.co/"),
        ("https://a.?a/", "a", ".", "https://a./"),
    ] {
        let result = suggest_one(url, typed);
        assert_eq!(result.completion, completion, "{url} {typed}");
        assert_eq!(result.items[0].url(), Some(top), "{url} {typed}");
    }
}

#[test]
fn folder_cuts_stay_inside_the_path_for_every_short_address() {
    let letters = ["a", "A", "/", "?", "#"];
    let paths = words(&letters, 2);
    let typed = words(&["a", "/", "?", "#"], 2);
    for display in words(&letters, 5) {
        let start = path_start(&display);
        if let Some(at) = start {
            assert_eq!(display.as_bytes()[at], b'/');
            assert!(!display[..at].contains(['/', '?', '#']));
        }
        for path in &paths {
            for q in &typed {
                let Some(cut) = folder_end(&display, path, q) else {
                    continue;
                };
                let start = start.expect("a cut needs a path");
                assert!(start <= cut && cut < display.len(), "{display} {path} {q}");
                assert_eq!(display.as_bytes()[cut], b'/');
                assert!(!display[..=cut].contains(['?', '#']));
                assert!(path.starts_with(&display[start..=cut]));
            }
        }
    }
}

#[test]
fn every_short_history_address_suggests_without_panicking() {
    let tails = words(&["a", ".", "/", "?", "#", "\u{e9}"], 3);
    let typed = words(&["a", ".", "/", "?", "\u{e9}", " "], 2);
    for tail in &tails {
        for url in [format!("https://a.{tail}"), format!("http://a{tail}")] {
            let index = SuggestionIndex::build(
                vec![PageRow {
                    url: &url,
                    title: "Page",
                    favicon: None,
                    visits: 3,
                    last_visit: 1,
                }],
                vec![],
            );
            let engines = built_in_engines();
            let options = SuggestOptions::new(&engines[0], 10);
            for q in &typed {
                let result = build_suggestions(q, &index, &[], &options);
                let mut keys = HashSet::new();
                assert!(
                    result.items.iter().all(|item| keys.insert(item.key())),
                    "{url} {q}"
                );
                if !result.completion.is_empty() {
                    assert!(!q.ends_with(char::is_whitespace), "{url} {q:?}");
                    assert!(
                        matches!(result.items.first(), Some(Suggestion::Page { .. })),
                        "{url} {q}"
                    );
                }
            }
        }
    }
}

#[test]
fn bounded_selection_matches_stable_order_for_all_short_ties_and_limits() {
    for code in 0..3usize.pow(6) {
        let rows: [_; 6] = std::array::from_fn(|at| (code / 3usize.pow(at as u32) % 3, at));
        let mut sorted = rows;
        sorted.sort_by_key(|row| row.0);
        for limit in 0..=7 {
            let best = best_by_key(rows, limit, |row| row.0);
            assert_eq!(best, sorted[..limit.min(sorted.len())]);
        }
    }
}

#[test]
fn every_unicode_scalar_counts_as_one_character_when_extending() {
    let mut bytes = [0; 4];
    for ch in char::MIN..=char::MAX {
        let text = ch.encode_utf8(&mut bytes);
        assert!(!session::extends(text.as_bytes(), text.as_bytes()));
        let mut two = [0; 5];
        two[..text.len()].copy_from_slice(text.as_bytes());
        let prefix = &two[..=text.len()];
        assert!(session::extends(prefix, prefix));
    }
}

#[test]
fn every_short_unicode_edit_matches_a_fresh_query() {
    let urls = [
        "https://a.test/İstanbul",
        "https://b.test/ΟΣ",
        "https://c.test/doc#one",
        "https://c.test/doc#two",
    ];
    let rows = urls.map(|url| PageRow {
        url,
        title: "xxab İSTANBUL ΟΣΑ 中日",
        favicon: None,
        visits: 3,
        last_visit: 1,
    });
    let index = Arc::new(SuggestionIndex::build(rows, [rows[0]]));
    let source = Arc::new([TabId::new("one"), TabId::new("two")]);
    let tabs = [0, 1].map(|i| OpenTabRow {
        id: &source[i],
        url: urls[i + 2],
        title: "a中 Σ",
        custom_title: Some("Öx"),
        favicon: None,
    });
    let engines = built_in_engines();
    let mut options = SuggestOptions::new(&engines[0], 10);
    let mut cache = SuggestionSession::default();
    let mut check = |typed: &str, options: &SuggestOptions<'_>| {
        let cold = build_suggestions(typed, &index, &tabs, options);
        let warm = cache.suggest(typed, &index, &source, tabs, options);
        assert_eq!(warm, cold, "{typed:?}");
    };
    for text in words(&["a", "b", "İ", "Σ", "中", " ", "/"], 3) {
        for (at, _) in text.char_indices() {
            check(&text[..at], &options);
        }
        check(&text, &options);
    }
    for current in [Some(&source[0]), Some(&source[1]), None] {
        options.current_tab = current;
        for query in ["ΟΣ", "ΟΣΑ", "ab", "a b", "中日", urls[2], urls[3]] {
            check(query, &options);
        }
    }
}

#[test]
fn tab_snapshot_is_consumed_only_on_change_and_all_sources_invalidate_hits() {
    let id = TabId::new("tab");
    let tab = OpenTabRow {
        id: &id,
        url: "https://alpha.example",
        title: "QZX",
        custom_title: None,
        favicon: None,
    };
    let engines = built_in_engines();
    let options = SuggestOptions::new(&engines[0], 10);
    let mut cache = SuggestionSession::default();
    let mut index = Arc::new(SuggestionIndex::default());
    let source = Arc::new(vec![tab]);
    let first = cache.suggest("qz", &index, &source, source.iter().copied(), &options);
    assert!(first.items.iter().any(|r| r.url() == Some(tab.url)));
    let forbidden = std::iter::once_with(|| panic!("unchanged tabs read twice"));
    let next = cache.suggest("qzx", &index, &source, forbidden, &options);
    assert!(next.items.iter().any(|r| r.url() == Some(tab.url)));
    let empty = Arc::new(Vec::new());
    let gone = cache.suggest("qzx", &index, &empty, empty.iter().copied(), &options);
    assert!(gone.items.iter().all(|r| r.url() != Some(tab.url)));
    let page = PageRow {
        url: tab.url,
        title: tab.title,
        favicon: None,
        visits: 4,
        last_visit: 1,
    };
    index = Arc::new(SuggestionIndex::build([page], []));
    let back = cache.suggest("qzx", &index, &empty, [], &options);
    assert!(back.items.iter().any(|r| r.url() == Some(tab.url)));
    cache.invalidate();
    Arc::get_mut(&mut index)
        .unwrap()
        .evict_history_row(tab.url)
        .unwrap();
    assert_eq!(cache.suggest("qzx", &index, &empty, [], &options), gone);
}

#[test]
fn dense_prefix_overflow_is_never_reused_as_a_complete_hit_set() {
    let urls: Vec<_> = (0..600)
        .map(|i| format!("https://test{i}.example"))
        .collect();
    let index = Arc::new(SuggestionIndex::build(
        [],
        urls.iter().enumerate().map(|(i, url)| PageRow {
            url,
            title: if i == 599 { "QZX" } else { "QZ" },
            favicon: None,
            visits: 0,
            last_visit: 0,
        }),
    ));
    let engines = built_in_engines();
    let options = SuggestOptions::new(&engines[0], 10);
    let mut cache = SuggestionSession::default();
    let source = Arc::new(());
    cache.suggest("qz", &index, &source, [], &options);
    let next = cache.suggest("qzx", &index, &source, [], &options);
    assert!(next.items.iter().any(|r| r.url() == Some(&urls[599])));
}

#[test]
fn tab_outside_leading_five_can_still_win_the_completed_site() {
    let index = SuggestionIndex::build(
        [PageRow {
            url: "https://site.example/",
            title: "Site",
            favicon: None,
            visits: 200,
            last_visit: 10,
        }],
        [],
    );
    let ids: Vec<_> = (0..7).map(|i| TabId::new(i.to_string())).collect();
    let urls: Vec<_> = (0..6)
        .map(|i| format!("https://site{i}.example/"))
        .chain(["https://site.example/deep".into()])
        .collect();
    let tabs: Vec<_> = ids
        .iter()
        .zip(&urls)
        .map(|(id, url)| OpenTabRow {
            id,
            url,
            title: if id == &ids[6] { "Deep" } else { "Site" },
            custom_title: None,
            favicon: None,
        })
        .collect();
    let engines = built_in_engines();
    let result = build_suggestions("site", &index, &tabs, &SuggestOptions::new(&engines[0], 10));
    assert_eq!(result.items[0].url(), Some(urls[6].as_str()));
}

#[test]
fn every_short_lru_trace_keeps_only_live_most_recent_queries() {
    for code in 0..4usize.pow(6) {
        let mut cache = session::Lru::<usize, u64, 2>::default();
        let mut expected = std::collections::VecDeque::new();
        let mut generation = 0;
        for step in 0..6 {
            let key = code / 4usize.pow(step) % 4;
            if key == 3 {
                generation += 1;
                cache.invalidate();
                expected.clear();
            } else {
                if let Some(at) = cache.entries.iter().position(|r| r.0 == key) {
                    assert_eq!(cache.promote(at), Some(&generation));
                } else {
                    cache.insert(key, generation);
                }
                expected.retain(|row| row != &(key, generation));
                expected.push_back((key, generation));
                if expected.len() > 2 {
                    expected.pop_front();
                }
            }
            assert_eq!(cache.promote(cache.entries.len()), None);
            assert_eq!(cache.promote(usize::MAX), None);
            assert_eq!(cache.generation, generation);
            assert_eq!(expected, cache.entries);
        }
    }
}

const NOW: Millis = 1_795_656_501_578;
const DAY: Millis = 86_400_000;

fn plain_score(q: &str, words: &[&str], url: &str, title: &str) -> f64 {
    let long = q.chars().count() >= 2;
    let ascii = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    let starts = |text: &str, word: &str| {
        word.chars().all(ascii) && text.split(|c| !ascii(c)).any(|w| w.starts_with(word))
    };
    let segment = |mark: char| url.contains(&format!("{mark}{q}"));
    let in_url = if url.starts_with(q) {
        100.0
    } else if !q.contains(['.', '/']) && (segment('.') || segment('/')) {
        60.0
    } else if long && url.contains(q) {
        30.0
    } else {
        0.0
    };
    let in_title = if title.starts_with(q) {
        40.0
    } else if title.contains(q) && (long || starts(title, q)) {
        20.0
    } else {
        0.0
    };
    if words.len() == 1 {
        return in_url + in_title;
    }
    let spaced = url.contains(char::is_whitespace);
    let whole = if spaced { in_url } else { 0.0 } + in_title;
    if whole > 0.0 {
        return whole;
    }
    let each = words.iter().map(|word| {
        if starts(title, word) {
            15.0
        } else if starts(url, word) {
            10.0
        } else if word.chars().count() >= 3 && (title.contains(word) || url.contains(word)) {
            5.0
        } else {
            f64::NEG_INFINITY
        }
    });
    each.sum::<f64>().max(0.0)
}

fn typed_len(shown: &str, q: &str) -> Option<usize> {
    let fold = |text: &str| {
        text.chars()
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let q = q.replace('ς', "σ");
    let mut ends = shown.char_indices().map(|(at, c)| at + c.len_utf8());
    ends.find(|&end| fold(&shown[..end]) == q)
}

type Rows = (String, Vec<Option<String>>);

fn exhaustive(typed: &str, pages: &[PageRow<'_>], limit: usize) -> Option<Rows> {
    let q = typed.trim().to_lowercase();
    let words: Vec<_> = q.split_whitespace().collect();
    let completes = words.len() == 1 && typed.trim() == typed;
    let mut hits = Vec::new();
    let mut folders = std::collections::BTreeMap::new();
    let mut site: Option<((Descending, usize), String, String)> = None;
    for (order, page) in pages.iter().enumerate() {
        let shown = display_url(page.url);
        let lower = shown.to_lowercase();
        let m = plain_score(&q, &words, &lower, &page.title.to_lowercase());
        if m == 0.0 {
            continue;
        }
        let visits = f64::from(page.visits);
        let (age, saved, used) = match page.last_visit {
            0 => (10.0, 20.0, 3.0),
            last => (((NOW - last) / DAY) as f64, 0.0, 0.0),
        };
        let s = m + (1.0 + visits).log2() * 8.0 - age + saved;
        let place = (120.0 + m) * (0.5 + (visits.min(10.0) + (1.0 + visits).log2() / 8.0) + used);
        let host = lower.split('/').next().unwrap().to_owned();
        let leads =
            m >= 40.0 && (typed.trim() == typed || words.len() > 1 || q == host || q == lower);
        let best = (Descending(s), order);
        hits.push((Descending(place), order, best, leads, page.url));
        if !completes || page.visits == 0 {
            continue;
        }
        if !q.contains('/') {
            if host.starts_with(&q) && site.as_ref().is_none_or(|(held, ..)| best < *held) {
                site = Some((best, host[q.len()..].to_owned(), format!("https://{host}/")));
            }
            continue;
        }
        let Some(end) = typed_len(&shown, &q) else {
            continue;
        };
        let cut = shown[end..].find('/').map(|at| end + at);
        let cut = cut.filter(|&at| page.url[8..].starts_with(&shown[..=at]));
        let stop = cut.unwrap_or(shown.len());
        let (visits, top, pick) = folders
            .entry(shown[host.len()..stop].to_owned())
            .or_insert((0, f64::MIN, None));
        *visits += page.visits;
        *top = s.max(*top);
        let choice = match cut {
            Some(at) => (
                shown[end..=at].to_owned(),
                format!("https://{}", &shown[..=at]),
            ),
            None => (shown[end..].to_owned(), page.url.to_owned()),
        };
        let key = (std::cmp::Reverse(cut.is_some()), best);
        if (cut.is_some() || lower.starts_with(&q))
            && pick.as_ref().is_none_or(|(held, _)| key < *held)
        {
            *pick = Some((key, choice));
        }
    }
    let folder = folders
        .into_iter()
        .filter_map(|(path, (visits, top, pick))| Some((visits, top, path, pick?.1)))
        .min_by_key(|(visits, top, path, _)| {
            (std::cmp::Reverse(*visits), Descending(*top), path.clone())
        });
    let inline = folder
        .map(|(.., choice)| choice)
        .or_else(|| site.map(|(_, text, url)| (text, url)))
        .filter(|(text, _)| !text.is_empty());
    if inline.is_none() && (fixup_url(&q).is_some() || spaced_address_guess(&q).is_some()) {
        return None;
    }
    let opener = hits.iter().min_by_key(|hit| hit.2).filter(|hit| hit.3);
    let (completion, first) = match inline {
        Some((text, url)) => (text, Some(url)),
        None => (String::new(), opener.map(|hit| hit.4.to_owned())),
    };
    hits.sort_by_key(|hit| (hit.0, hit.2));
    let mut rows = vec![first, None];
    rows.extend(
        hits.iter()
            .take(limit + 1)
            .map(|hit| Some(hit.4.to_owned())),
    );
    let mut seen = HashSet::new();
    rows.retain(|row| seen.insert(row.clone()));
    rows.truncate(limit);
    Some((completion, rows))
}

#[test]
fn every_edit_matches_an_exhaustive_scoring_of_every_page() {
    let build = |bump: u32| -> Vec<_> {
        let page = |i: u32| {
            let heavy = i < 60 || i % 100 < 6;
            let visits = match i {
                860.. => 0,
                _ if heavy => 9,
                _ => 1 + bump * (i % 3),
            };
            let (url, title) = match i % 9 {
                0 => (format!("site.test/a/b/{i}"), "alpha alpha beta"),
                1 => (format!("site.test/a%20b/c/{i}"), "Beta alpha Alpha"),
                2 => (format!("site.test/a%20b/{i}"), "a a b"),
                3 => (format!("docs.site.test/İst/{i}"), "İSTANBUL résumé"),
                4 if heavy => (format!("site.test/ΟΔΟΣ/x/{i}"), "site.test/οδοσ/ map"),
                4 => (format!("site.test/ΟΔΟΣ/y/{i}"), "site.test/οδοσ/ map"),
                5 => (format!("s{i}.test/ΟΔΟΣ"), "ΟΔΟΣ \u{212a}elvin"),
                6 => (format!("site.test/{i}"), "Straße 東京天気"),
                7 => (format!("x.test/site/alpha/{i}"), ""),
                _ => (format!("site.test/a/c/{i}/e"), "Alphabet"),
            };
            (format!("https://{url}"), title, visits)
        };
        (0..900).map(page).collect()
    };
    let engines = built_in_engines();
    let mut options = SuggestOptions::new(&engines[0], NOW);
    options.limit = 4;
    let mut session = SuggestionSession::default();
    let source = Arc::new(());
    let mut compared = 0;
    for bump in 0..2 {
        let pages = build(bump);
        let rows: Vec<_> = pages
            .iter()
            .zip(0..)
            .map(|((url, title, visits), i)| PageRow {
                url,
                title,
                favicon: None,
                visits: *visits,
                last_visit: if *visits == 0 { 0 } else { NOW - i % 4 * DAY },
            })
            .collect();
        let (history, saved) = rows.split_at(860);
        let index = SuggestionIndex::build(history.iter().copied(), saved.iter().copied());
        let index = Arc::new(index);
        for text in [
            "alpha alpha beta",
            "a a a",
            "beta alpha alpha",
            "site.test/a/b/",
            "site.test/a b/c",
            "SITE.test/ΟΔΟσ/",
            "site.test/οδος/x",
            "docs.site.test/İst/",
            "istanbul",
            "İSTANBUL RÉSUMÉ",
            "ΟΔΟΣ kelvin",
            "straße 東京",
            "東京天気",
        ] {
            let ends: Vec<_> = text
                .char_indices()
                .map(|(at, c)| at + c.len_utf8())
                .collect();
            for &end in ends.iter().chain(ends.iter().rev()) {
                let typed = &text[..end];
                let Some(expected) = exhaustive(typed, &rows, options.limit) else {
                    continue;
                };
                for result in [
                    build_suggestions(typed, &index, &[], &options),
                    session.suggest(typed, &index, &source, [], &options),
                ] {
                    let shown = result.items.iter().map(|item| match item {
                        Suggestion::Page { url, .. } => Some(url.clone()),
                        _ => None,
                    });
                    assert_eq!((result.completion, shown.collect()), expected, "{typed:?}");
                    compared += 1;
                }
            }
        }
    }
    assert!(compared > 300, "{compared}");
}

fn unpruned_index(index: &SuggestionIndex) -> SuggestionIndex {
    let mut copy = index.clone();
    copy.filters = index.filters.unpruned();
    copy
}

fn visited<'a>(url: &'a str, title: &'a str, visits: u32, days: i64) -> PageRow<'a> {
    PageRow {
        url,
        title,
        favicon: None,
        visits,
        last_visit: NOW - days * DAY,
    }
}

#[test]
fn a_page_that_only_just_reaches_the_floors_is_kept() {
    let engines = built_in_engines();
    let mut options = SuggestOptions::new(&engines[0], NOW);
    options.limit = 4;
    let urls: Vec<_> = (0..8).map(|i| format!("https://site{i}.test/p")).collect();
    let shown = |index: &SuggestionIndex, tabs: &[OpenTabRow<'_>]| {
        let result = build_suggestions("site", index, tabs, &options);
        let rows = result.items.iter().map(|item| match item {
            Suggestion::Page { url, .. } => Some(url.clone()),
            _ => None,
        });
        (result.completion, rows.collect::<Vec<_>>())
    };
    let ladder = |first: PageRow<'static>, rest: (u32, i64), last: (u32, i64)| -> Vec<_> {
        let rest = urls[..6].iter().map(|url| visited(url, "", rest.0, rest.1));
        let last = visited(&urls[7], "", last.0, last.1);
        std::iter::once(first).chain(rest).chain([last]).collect()
    };
    let opener = "https://site.test/p";
    let named: Vec<_> = (0..7).map(|i| format!("https://p{i}.test/")).collect();
    let uses = [(5, 3); 6].into_iter().chain([(4, 0)]);
    let named = named.iter().zip(uses);

    for rows in [
        ladder(visited(opener, "", 9, 0), (9, 0), (10, 0)),
        ladder(visited(opener, "site", 0, 0), (5, 3), (4, 0)),
        named
            .map(|(url, (visits, days))| visited(url, "site", visits, days))
            .collect(),
    ] {
        let index = SuggestionIndex::build(rows.iter().copied(), []);
        assert_eq!(Some(shown(&index, &[])), exhaustive("site", &rows, 4));
    }

    for (last, first) in [(1, None), (0, Some(visited(opener, "", 9, 0)))] {
        let level = urls.iter().map(|url| visited(url, "", 3, 0));
        let level: Vec<_> = first.into_iter().chain(level).collect();
        let (late, early): (Vec<_>, Vec<_>) =
            level.iter().copied().partition(|row| row.url == urls[last]);
        let mut index = IncrementalIndex::build(early, []);
        assert!(index.update_history(&urls[last], late.first().copied(), 100));
        assert_eq!(
            Some(shown(&index.ranking, &[])),
            exhaustive("site", &level, 4)
        );
    }

    let rows = ladder(visited(opener, "site", 9, 0), (9, 7), (8, 0));
    let index = SuggestionIndex::build(rows.iter().copied(), []);
    let id = TabId::new("open");
    let tab = OpenTabRow {
        id: &id,
        url: &urls[7],
        title: "",
        custom_title: None,
        favicon: None,
    };
    let result = build_suggestions("site", &index, &[tab], &options);
    let expected = build_suggestions("site", &unpruned_index(&index), &[tab], &options);
    assert_eq!(result, expected);
    let (_, with_tab) = shown(&index, &[tab]);
    assert!(with_tab.contains(&Some(urls[7].clone())), "{with_tab:?}");
}

#[test]
fn duplicate_renamed_tab_outside_leading_five_can_still_win_site_tab() {
    let index = SuggestionIndex::build(
        [PageRow {
            url: "https://site.example/",
            title: "Site",
            favicon: None,
            visits: 200,
            last_visit: 10,
        }],
        [],
    );
    let ids: Vec<_> = (0..8).map(|i| TabId::new(i.to_string())).collect();
    let urls: Vec<_> = (0..6)
        .map(|i| format!("https://site{i}.example/"))
        .chain([
            "https://site.example/deep".into(),
            "https://site.example/deep".into(),
        ])
        .collect();
    let tabs: Vec<_> = ids
        .iter()
        .zip(&urls)
        .enumerate()
        .map(|(i, (id, url))| OpenTabRow {
            id,
            url,
            title: if i >= 6 { "Deep" } else { "Site" },
            custom_title: (i >= 6).then_some(if i == 6 { "Renamed One" } else { "Renamed Two" }),
            favicon: None,
        })
        .collect();
    let engines = built_in_engines();
    let result = build_suggestions("site", &index, &tabs, &SuggestOptions::new(&engines[0], 10));
    assert_eq!(result.items[0].url(), Some("https://site.example/deep"));
}

#[test]
fn skipping_low_pages_never_changes_a_row_a_tag_or_a_tab() {
    let engines = built_in_engines();
    let options = SuggestOptions::new(&engines[0], NOW);
    let ids: Vec<_> = (0..8).map(|i| TabId::new(i.to_string())).collect();
    for (pages, custom) in [
        (300, None),
        (300, Some("Mine")),
        (700, None),
        (700, Some("Mine")),
    ] {
        let urls: Vec<_> = (0..pages)
            .map(|i| format!("https://site{i}.example/"))
            .chain(["https://site.example/deep".into()])
            .collect();
        let deep = &urls[pages];
        let rows = urls.iter().enumerate().map(|(i, url)| {
            let visits = if i % 50 == 7 { 40 } else { 1 };
            visited(url, if url == deep { "Deep" } else { "Site" }, visits, 3)
        });
        let site = visited("https://site.example/", "Site", 200, 0);
        let index = Arc::new(SuggestionIndex::build([site].into_iter().chain(rows), []));
        let tabs: Vec<_> = ids
            .iter()
            .zip(urls[..6].iter().chain([deep, deep]))
            .map(|(id, url)| OpenTabRow {
                id,
                url,
                title: if url == deep { "Deep" } else { "Site" },
                custom_title: custom.filter(|_| id == &ids[7]),
                favicon: None,
            })
            .collect();

        let unpruned = unpruned_index(&index);
        let source = Arc::new(());
        let mut kept = SuggestionSession::default();
        for text in ["site299.example", "site650", "site.example/deep", "deep"] {
            for end in 1..=text.len() {
                let typed = &text[..end];
                let expected = build_suggestions(typed, &unpruned, &tabs, &options);
                let skipping = build_suggestions(typed, &index, &tabs, &options);
                assert_eq!(skipping, expected, "{typed} {pages} {custom:?}");
                for _ in 0..2 {
                    let result = kept.suggest(typed, &index, &source, tabs.clone(), &options);
                    assert_eq!(result, expected, "{typed} {pages} {custom:?}");
                }
            }
        }

        let result = build_suggestions("site", &index, &tabs, &options);
        assert_eq!(
            result,
            build_suggestions("site", &unpruned, &tabs, &options)
        );
        let Suggestion::Page { url, tab_id, .. } = &result.items[0] else {
            panic!("{:?}", result.items[0]);
        };
        let winner = if custom.is_some() { &ids[7] } else { &ids[6] };
        assert_eq!((url, tab_id.as_ref()), (deep, Some(winner)));
        assert_eq!(
            result.via_of(&result.items[0]),
            Some(SuggestionVia::MatchingTab)
        );
    }
}
