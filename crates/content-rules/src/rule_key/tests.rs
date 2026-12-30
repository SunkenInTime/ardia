use std::collections::{BTreeMap, BTreeSet};

use super::{Next, next, stored_set, text_key, user_key, user_rules};
use crate::packer::{RULE_BUDGET, lists};
use crate::user_filters::{RejectedUserFilters, SavedRule, UserFilters, parse};
use crate::{complete_set, identifiers, key, stale};

const LINES: [&str; 12] = [
    "||a.example^",
    "@@||a.example^",
    "||a.example^$important",
    "! a note",
    "a.example##.promo",
    "a.example#@#.promo",
    "||b.example^",
    "@@||b.example^$script",
    "||a.example/x^",
    "||b.example^$frame,image,domain=c.example|d.example",
    "bad$unknown",
    "",
];

fn bundled() -> Vec<String> {
    let rule = |kind: &str, at: usize| {
        format!(r#"{{"action":{{"type":"{kind}"}},"trigger":{{"url-filter":"r{at}"}}}}"#)
    };
    let mut text = String::new();
    for at in [5, 10, 20, 30, 35, 40, 50] {
        text += &format!("b{at}\t{}\n", rule("block", at));
        text += &format!("a{at}\t{}\n", rule("ignore-previous-rules", at));
    }
    text += &format!("p10.1.1\t{}\n", rule("block", 1));
    text += &format!("c\t{}\n", rule("css-display-none", 2));
    vec![text]
}

fn left(filters: &UserFilters, rejected: Option<&RejectedUserFilters>) -> BTreeSet<String> {
    rejected
        .filter(|rejected| rejected.digest == filters.digest)
        .and_then(|rejected| rejected.rules.clone())
        .into_iter()
        .flatten()
        .collect()
}

#[derive(Default)]
struct Seen {
    outputs: BTreeMap<Option<String>, Vec<String>>,
    keys: BTreeMap<Vec<String>, Option<String>>,
}

impl Seen {
    fn check(
        &mut self,
        bundled: &[String],
        filters: &UserFilters,
        rejected: Option<&RejectedUserFilters>,
    ) {
        let in_text_order = filters.network_rules(&left(filters, rejected));
        let output = lists(bundled, &in_text_order);
        assert_eq!(lists(bundled, &user_rules(filters, rejected)), output);
        let key = user_key(filters, rejected);
        assert_eq!(key.is_none(), in_text_order.is_empty());
        let known = self.outputs.entry(key.clone()).or_insert(output.clone());
        assert_eq!(*known, output, "one key for two outputs: {filters:?}");
        let known = self.keys.entry(output).or_insert(key.clone());
        assert_eq!(*known, key, "two keys for one output: {filters:?}");
    }
}

#[test]
fn keys_and_packed_lists_match_one_to_one_for_every_short_text() {
    let bundled = bundled();
    let mut seen = Seen::default();
    let mut texts = 0;
    for length in 0..=4 {
        for course in 0..LINES.len().pow(length) {
            let text: Vec<&str> = (0..length)
                .map(|at| LINES[course / LINES.len().pow(at) % LINES.len()])
                .collect();
            seen.check(&bundled, &parse(&text.join("\n")), None);
            texts += 1;
        }
    }
    assert_eq!(texts, 22_621);
    assert_eq!(seen.outputs.len(), 849);
}

struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize % limit
    }

    fn line(&mut self) -> String {
        let host = ["a.example", "B.example", "ads.shop.example", "x"][self.below(4)];
        let options = [
            "",
            "$script",
            "$image,3p",
            "$important",
            "$match-case",
            "$all",
        ][self.below(6)];
        match self.below(9) {
            0 => format!("! note {}", self.below(9)),
            1 => format!("{host}##.promo-{}", self.below(4)),
            2 => format!("{host}#@#.promo-{}", self.below(4)),
            3 => format!("@@||{host}^{options}"),
            4 => format!("/path-{}/*{options}", self.below(4)),
            5 => format!("0.0.0.0 {host}"),
            6 => format!("@@|https://{host}/|{options}"),
            7 => LINES[self.below(LINES.len())].to_owned(),
            _ => format!("||{host}^{options}"),
        }
    }
}

#[test]
fn keys_and_packed_lists_match_after_every_edit_and_refusal() {
    let bundled = bundled();
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let mut seen = Seen::default();
    for _ in 0..2_000 {
        let mut text: Vec<String> = (0..random.below(6)).map(|_| random.line()).collect();
        let mut rejected = None;
        for _ in 0..8 {
            let at = random.below(text.len() + 1);
            match random.below(5) {
                0 if at < text.len() => drop(text.remove(at)),
                1 if at < text.len() => {
                    let other = random.below(text.len());
                    text.swap(at, other);
                }
                2 if at < text.len() => text.insert(at, text[at].clone()),
                _ => text.insert(at, random.line()),
            }
            let filters = parse(&text.join("\n"));
            seen.check(&bundled, &filters, rejected.as_ref());
            if random.below(3) == 0 {
                rejected = Some(RejectedUserFilters {
                    digest: filters.digest.clone(),
                    error: String::new(),
                    rules: Some(
                        filters
                            .network
                            .iter()
                            .filter(|_| random.below(2) == 0)
                            .map(|rule| rule.json.clone())
                            .collect(),
                    ),
                });
                seen.check(&bundled, &filters, rejected.as_ref());
            }
        }
    }
    assert!(seen.outputs.len() > 5_000, "{}", seen.outputs.len());
}

#[test]
fn keys_and_packed_lists_match_where_the_rules_split_into_two_lists() {
    let mut bundled = bundled();
    for at in 0..RULE_BUDGET - 17 {
        bundled[0] += &format!("b{}\t{{\"action\":{at}}}\n", 1 + at % 60);
    }
    let mut seen = Seen::default();
    for allows in 0..3 {
        for blocks in 0..3 {
            for allows_first in [true, false] {
                let mut text = vec!["||a.example^"; blocks];
                text.splice(
                    if allows_first { 0..0 } else { blocks..blocks },
                    vec!["@@||b.example^"; allows],
                );
                seen.check(&bundled, &parse(&text.join("\n")), None);
            }
        }
    }
    assert_eq!(seen.outputs.len(), 9);
    let counts: BTreeSet<usize> = seen.keys.keys().map(Vec::len).collect();
    assert_eq!(counts.len(), 2, "{counts:?}");
}

#[test]
fn rules_from_a_damaged_file_never_share_a_key() {
    let mut keys = BTreeSet::new();
    let mut made = 0;
    for cuts in 0u32..1 << 4 {
        for kind in 0..4 {
            let mut network = vec![SavedRule::default()];
            for (at, byte) in "\0\n\u{1}ab".chars().enumerate() {
                if at > 0 && cuts & 1 << (at - 1) != 0 {
                    network.push(SavedRule::default());
                }
                let last = network.last_mut().unwrap();
                last.json.push(byte);
                last.priority = i64::from(kind & 1);
                last.exception = kind & 2 != 0;
            }
            let filters = UserFilters {
                network,
                ..UserFilters::default()
            };
            keys.insert(user_key(&filters, None));
            made += 1;
        }
    }
    assert_eq!(keys.len(), made);
}

#[derive(Default)]
struct Store {
    stored: Vec<String>,
    installed: String,
}

impl Store {
    fn compiled_bytes(&mut self, text: &str) -> usize {
        let filters = parse(text);
        let wanted = key(None, &[], user_key(&filters, None).as_deref());
        let found = complete_set(&wanted, &self.stored).is_some();
        let previous = std::mem::replace(&mut self.installed, wanted.clone());
        if found {
            return 0;
        }
        let made = lists(&bundled(), &user_rules(&filters, None));
        let names = identifiers(&wanted, made.len());
        self.stored.extend(names.clone());
        let old = stale(&self.stored, &names.into_iter().collect(), &previous);
        self.stored.retain(|name| !old.contains(name));
        made.iter().map(String::len).sum()
    }
}

#[test]
fn only_an_edit_that_changes_a_packed_list_compiles_anything() {
    let mut store = Store::default();
    let base = "||ads.example^\n@@||cdn.example^";
    assert!(store.compiled_bytes(base) > 0);
    for text in [
        "||ads.example^\n@@||cdn.example^\n! a note",
        "news.example##.promo\n||ads.example^\n@@||cdn.example^",
        "||ads.example^\n@@||cdn.example^\nnews.example#@#.promo\nx##+js(foo)",
        "||ads.example^\r\n\r\n  @@||cdn.example^  ",
        "@@||cdn.example^\n||ads.example^",
        "||ads.example^\n@@||cdn.example^\n@@||shop.example^$document",
        base,
    ] {
        assert_eq!(store.compiled_bytes(text), 0, "{text:?}");
    }
    for text in [
        "||ads.example^",
        "||ads.example^\n||ads.example^\n@@||cdn.example^",
        "||ads.example^\n||new.example^\n@@||cdn.example^",
        "||new.example^\n||ads.example^\n@@||cdn.example^",
        "||ads.example^$important\n@@||cdn.example^",
        "||ads.example^$image\n@@||cdn.example^",
    ] {
        assert!(store.compiled_bytes(text) > 0, "{text:?}");
        assert_eq!(store.stored.len(), 2 * lists(&bundled(), &[]).len());
        assert_eq!(store.compiled_bytes(base), 0);
    }
}

#[test]
fn lists_compiled_before_the_key_changed_are_still_found_unless_a_filter_was_left_out() {
    let filters = parse("||ads.example^\n||shop.example^\n! a note");
    let rejected = RejectedUserFilters {
        digest: filters.digest.clone(),
        error: String::new(),
        rules: Some(vec![filters.network[0].json.clone()]),
    };
    assert_eq!(filters.digest, "76d52086aceeb793");
    assert_eq!(text_key(&filters, None), Some(filters.digest.as_str()));
    assert_eq!(text_key(&filters, Some(&rejected)), None);
    assert_eq!(text_key(&parse("! a note"), None), None);
    let old = key(None, &[], text_key(&filters, None));
    assert_ne!(old, key(None, &[], user_key(&filters, None).as_deref()));
    let stored = identifiers(&old, 2);
    assert_eq!(complete_set(&old, &stored), Some(stored));
}

fn names(text: &str) -> [String; 2] {
    let filters = parse(text);
    let by_rules = user_key(&filters, None);
    [by_rules.as_deref(), text_key(&filters, None)].map(|user| key(None, &[], user))
}

#[test]
fn a_note_after_the_update_stores_the_lists_where_the_next_start_looks() {
    let (text, with_a_note) = ("||ads.example^", "||ads.example^\n! a note");
    let stored_before = identifiers(&names(text)[1], 2);
    assert!(stored_set(&names(text), &stored_before).is_some());
    assert_eq!(stored_set(&names(with_a_note), &stored_before), None);
    let stored_after = identifiers(&names(with_a_note)[0], 2);
    for text in [text, with_a_note, "||ads.example^\n! another"] {
        assert!(
            stored_set(&names(text), &stored_after).is_some(),
            "{text:?}"
        );
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Pending {
    wanted: String,
    lists: Vec<String>,
    compiled: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Session {
    text: &'static str,
    key: String,
    lists: Vec<String>,
    pending: Option<Pending>,
    failed: Option<String>,
    stored: Vec<String>,
}

impl Session {
    fn reselect(mut self) -> Self {
        let names = names(self.text);
        let loading = self.pending.is_some();
        let failed = self.failed.as_deref();
        if next(&names, &self.key, &self.lists, loading, failed) == Next::Load {
            let found = stored_set(&names, &self.stored);
            self.pending = Some(Pending {
                compiled: found.is_none(),
                lists: found.unwrap_or_else(|| identifiers(&names[0], 2)),
                wanted: names[0].clone(),
            });
        }
        self
    }

    fn edit(mut self, text: &'static str) -> Self {
        self.text = text;
        if !parse(text).network.is_empty() {
            self.failed = None;
        }
        self.reselect()
    }

    fn finish(mut self, worked: bool) -> Self {
        let Some(made) = self.pending.take() else {
            return self;
        };
        if !worked {
            self.failed = Some(made.wanted);
            return self.reselect();
        }
        if made.compiled {
            self.stored.extend(made.lists.clone());
        }
        if made.wanted == names(self.text)[0] {
            let previous = std::mem::replace(&mut self.key, made.wanted);
            self.lists = made.lists;
            if made.compiled {
                let current = self.lists.iter().cloned().collect();
                let old = stale(&self.stored, &current, &previous);
                self.stored.retain(|name| !old.contains(name));
            }
        }
        self.stored.sort();
        self.stored.dedup();
        self.reselect()
    }

    fn restart(self) -> Self {
        Self {
            text: self.text,
            stored: self.stored,
            ..Self::default()
        }
        .reselect()
    }
}

#[test]
fn after_every_order_of_edits_and_compiles_the_next_start_compiles_nothing() {
    const TEXTS: [&str; 5] = [
        "||a.example^",
        "||a.example^\n! a note",
        "||a.example^\n||b.example^",
        "||a.example^\n||b.example^\n! a note",
        "! a note",
    ];
    let updated = Session {
        text: TEXTS[0],
        stored: identifiers(&names(TEXTS[0])[1], 2),
        ..Session::default()
    };
    let mut open = vec![updated.reselect()];
    assert!(open[0].pending.as_ref().is_some_and(|made| !made.compiled));
    let mut seen = BTreeSet::new();
    while let Some(session) = open.pop() {
        if !seen.insert(session.clone()) {
            continue;
        }
        if session.pending.is_none() && session.failed.is_none() {
            assert_eq!(session.key, names(session.text)[0], "{session:?}");
            let started = session.clone().restart();
            assert!(
                started.pending.as_ref().is_some_and(|made| !made.compiled),
                "the next start compiles: {session:?}"
            );
        }
        let mut settled = session.clone();
        for _ in 0..3 {
            settled = settled.finish(true);
        }
        assert_eq!(settled.pending, None, "{session:?}");
        open.extend(TEXTS.map(|text| session.clone().edit(text)));
        open.extend([true, false].map(|worked| session.clone().finish(worked)));
        open.push(session.restart());
    }
    assert!(seen.len() > 100, "{}", seen.len());
}
