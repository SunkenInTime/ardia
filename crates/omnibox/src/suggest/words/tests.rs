use super::super::*;
use super::COUNTED_WORDS;
use std::cell::RefCell;

const VOCABULARY: [&str; 26] = [
    "a", "ab", "abc", "the", "them", "of", "ΟΣ", "ΟΔΟΣ", "οδος", "οδοσ", "İ", "i\u{307}", "I",
    "straße", "STRASSE", "中", "中日", "é", "É", "e\u{301}", "9", "99", "/", "a.b", ".", "-",
];
const SEPARATORS: [&str; 5] = [" ", "  ", "\t", "\u{a0}", "\u{3000}"];

struct Rng(u64);

impl Rng {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }

    fn word(&mut self) -> &'static str {
        VOCABULARY[self.below(VOCABULARY.len())]
    }

    fn typed(&mut self) -> String {
        let distinct: Vec<_> = (0..=self.below(12)).map(|_| self.word()).collect();
        let mut text = String::new();
        for _ in 0..=self.below(30) {
            text.push_str(distinct[self.below(distinct.len())]);
            text.push_str(SEPARATORS[self.below(SEPARATORS.len())]);
        }
        text.trim().to_lowercase()
    }
}

fn every_repeat(q: &str) -> Query {
    let tokens: Vec<QueryToken> = q
        .split_whitespace()
        .map(|token| QueryToken::new(token, 1.0))
        .collect();
    let needle = tokens
        .iter()
        .max_by_key(|t| t.raw.len())
        .map(|t| finder(&t.raw))
        .unwrap_or_else(|| finder(""));
    Query {
        word_count: tokens.len(),
        needle,
        tokens,
        ..Query::new(q)
    }
}

struct Pages {
    index: SuggestionIndex,
    unpruned: SuggestionIndex,
    tabs: Tabs,
}

fn pages(rng: &mut Rng) -> Pages {
    let all = VOCABULARY.join(" ");
    let rows: Vec<(String, String)> = (0..150)
        .map(|i| {
            let title: Vec<_> = (0..=rng.below(9)).map(|_| rng.word()).collect();
            let title = if i % 25 == 0 {
                all.clone()
            } else {
                title.join(" ")
            };
            let path = [rng.word(), rng.word(), rng.word()].join(["/", "-", " "][i % 3]);
            (format!("https://site{i}.test/{path}"), title)
        })
        .collect();
    let index = SuggestionIndex::build(
        rows.iter().enumerate().map(|(i, (url, title))| PageRow {
            url,
            title,
            favicon: None,
            visits: i as u32 % 7,
            last_visit: 1,
        }),
        [],
    );
    let ids: Vec<_> = (0..6).map(|i| TabId::new(i.to_string())).collect();
    let tabs = Tabs::new(
        &index,
        ids.iter()
            .zip(rows.iter().step_by(20))
            .map(|(id, (url, title))| OpenTabRow {
                id,
                url,
                title,
                custom_title: Some("the ΟΔΟΣ of the ab"),
                favicon: None,
            }),
        None,
        true,
    );
    let mut unpruned = index.clone();
    unpruned.filters = index.filters.unpruned();
    Pages {
        index,
        unpruned,
        tabs,
    }
}

type Trace = (Vec<(bool, usize, u64)>, Vec<(usize, u64)>);

fn trace(
    query: &Query,
    q: &str,
    index: &SuggestionIndex,
    tabs: &Tabs,
    cache: Option<&mut Queries>,
) -> Trace {
    let filter = QueryFilter::new(query);
    let floor = Cell::new(0.0);
    let asked = RefCell::new(Vec::new());
    let skip = |at: usize, m: f64| {
        asked.borrow_mut().push((at, m.to_bits()));
        m < floor.get()
    };
    let hits = session::scores(index, tabs, query, q, &filter, &skip, cache)
        .map(|(hit, m)| {
            floor.set(f64::max(floor.get(), m * 0.7));
            match hit {
                Hit::Listed(at) => (true, at, m.to_bits()),
                Hit::Extra(at) => (false, at, m.to_bits()),
            }
        })
        .collect();
    (hits, asked.into_inner())
}

#[derive(Default)]
struct Caches {
    once: Queries,
    every: Queries,
}

fn check(q: &str, pages: &Pages, caches: &mut Caches) -> usize {
    let (once, every) = (Query::new(q), every_repeat(q));
    assert_eq!(once.word_count, every.tokens.len(), "{q:?}");
    let mut matched = 0;
    for c in &pages.index.pages {
        let score = once.score(c);
        assert_eq!(score.to_bits(), every.score(c).to_bits(), "{q:?} {}", c.url);
        matched += usize::from(score > 0.0);
    }
    for index in [&pages.index, &pages.unpruned] {
        assert_eq!(
            trace(&once, q, index, &pages.tabs, None),
            trace(&every, q, index, &pages.tabs, None),
            "{q:?}"
        );
    }
    assert_eq!(
        trace(&once, q, &pages.index, &pages.tabs, Some(&mut caches.once)),
        trace(
            &every,
            q,
            &pages.index,
            &pages.tabs,
            Some(&mut caches.every)
        ),
        "{q:?}"
    );
    matched
}

#[test]
fn every_short_repetition_scores_like_every_word_on_its_own() {
    let pages = pages(&mut Rng(0x9E37_79B9_7F4A_7C15));
    let mut caches = Caches::default();
    let mut layer = vec![String::new()];
    let mut matched = 0;
    for _ in 0..4 {
        layer = layer
            .iter()
            .flat_map(|text| {
                ["a", "ab", "the", "them", "οδος", "οδοσ"].map(|word| format!("{text} {word}"))
            })
            .collect();
        for text in &layer {
            matched += check(text.trim_start(), &pages, &mut caches);
        }
    }
    assert!(matched > 1_000, "{matched}");
}

#[test]
fn random_repetitions_score_like_every_word_on_its_own_at_every_keystroke() {
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    let pages = pages(&mut rng);
    let mut caches = Caches::default();
    let mut matched = 0;
    for _ in 0..1_000 {
        matched += check(&rng.typed(), &pages, &mut caches);
    }
    for _ in 0..40 {
        let text = rng.typed();
        for (at, _) in text.char_indices().skip(1) {
            check(text[..at].trim_end(), &pages, &mut caches);
        }
    }
    assert!(matched > 1_000, "{matched}");
}

#[test]
fn a_repeated_word_is_kept_once_with_its_count() {
    for times in [1, 2, 9, 1_000, 25_000] {
        let query = Query::new(&"the of ".repeat(times));
        let kept: Vec<_> = query
            .tokens
            .iter()
            .map(|token| (token.raw.as_str(), token.times))
            .collect();
        assert_eq!(kept, [("the", times as f64), ("of", times as f64)]);
        assert_eq!(query.word_count, 2 * times);
        assert!(matches!(
            QueryFilter::new(&query),
            QueryFilter::Pairs { tokens, singles } if tokens.len() == 2 && singles.is_empty()
        ));
    }
    let distinct: Vec<_> = (0..COUNTED_WORDS + 3).map(|i| format!("w{i}")).collect();
    let twice = Query::new(&[distinct.join(" "), distinct.join(" ")].join(" "));
    let counted = distinct[..COUNTED_WORDS].iter().map(|word| (word, 2.0));
    let later = distinct[COUNTED_WORDS..].iter().map(|word| (word, 1.0));
    let kept = twice.tokens.iter().map(|token| (&token.raw, token.times));
    assert!(kept.eq(counted.chain(later.clone()).chain(later)));
}
