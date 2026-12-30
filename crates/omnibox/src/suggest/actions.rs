use super::{CommandAction, is_subsequence, words::count_words};
use std::ops::Range;
use std::sync::Arc;

pub struct PreparedAction {
    action: CommandAction,
    names: Vec<ActionName>,
}

impl PreparedAction {
    pub fn new(action: CommandAction) -> Arc<Self> {
        let names = action_names(&action);
        Arc::new(Self { action, names })
    }

    pub fn action(&self) -> &CommandAction {
        &self.action
    }
}

struct ActionName {
    lower: String,
    words: Vec<Range<usize>>,
    plain: String,
}

fn action_names(action: &CommandAction) -> Vec<ActionName> {
    std::iter::once(&action.title)
        .chain(&action.keywords)
        .map(|name| {
            let lower = name.to_lowercase();
            let mut plain = String::with_capacity(lower.len());
            let mut words = Vec::new();
            for word in lower
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|word| !word.is_empty())
            {
                let start = plain.len();
                plain.push_str(word);
                words.push(start..plain.len());
            }
            ActionName {
                lower,
                words,
                plain,
            }
        })
        .collect()
}

fn action_words(q: &str) -> Vec<(&str, f64)> {
    count_words(
        q.split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty()),
    )
}

fn fuzzy_score(q: &str, tokens: &[(&str, f64)], name: &ActionName) -> f64 {
    let ActionName {
        lower: t,
        words,
        plain,
    } = name;
    if t == q {
        return 1000.0;
    }
    let mut score = if t.starts_with(q) { 200.0 } else { 0.0 };
    for &(token, times) in tokens {
        if let Some(i) = words.iter().position(|w| {
            plain
                .get(w.clone())
                .is_some_and(|word| word.starts_with(token))
        }) {
            score += times * (60.0 + token.len() as f64 * 4.0 - i as f64 * 2.0);
        } else if token.len() >= 3 && t.contains(token) {
            score += times * (25.0 + token.len() as f64);
        } else if token.len() >= 2 && is_subsequence(token, plain) {
            score += times * 8.0;
        } else {
            return 0.0;
        }
    }
    score - words.len() as f64
}

pub fn match_actions<'a>(
    query: &str,
    actions: &'a [CommandAction],
    limit: usize,
) -> Vec<(&'a CommandAction, f64, bool)> {
    match_command_actions(query, actions, &[], limit)
}

pub(super) fn match_command_actions<'a>(
    query: &str,
    actions: &'a [CommandAction],
    prepared: &'a [Arc<PreparedAction>],
    limit: usize,
) -> Vec<(&'a CommandAction, f64, bool)> {
    let q = query
        .trim()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if q.chars().count() < 2 {
        return Vec::new();
    }
    let tokens = action_words(&q);
    let hits = actions
        .iter()
        .map(|action| (action, None))
        .chain(prepared.iter().map(|p| (&p.action, Some(&p.names))))
        .filter_map(|(action, names)| {
            let fallback;
            let names = match names {
                Some(names) => names,
                None => {
                    fallback = action_names(action);
                    &fallback
                }
            };
            let mut exact = false;
            let score = names
                .iter()
                .enumerate()
                .map(|(i, name)| {
                    exact |= name.lower == q;
                    fuzzy_score(&q, &tokens, name) - if i > 0 { 5.0 } else { 0.0 }
                })
                .fold(f64::NEG_INFINITY, f64::max);
            (score > 0.0).then_some((action, score, exact))
        });
    super::best_by_key(hits, limit, |hit| (!hit.2, super::Descending(hit.1)))
}

#[cfg(test)]
mod tests {
    use super::super::words::COUNTED_WORDS;
    use super::*;

    #[test]
    fn repeated_words_score_an_action_like_every_word_on_its_own() {
        let long = "x ".repeat(40) + "open the new tab page in a window of its own über";
        let names = action_names(&CommandAction {
            id: "new-tab".into(),
            title: "Open the New Tab Page in a Window of Its Own Über".into(),
            keywords: vec!["tab-tab ÜBER".into(), long],
            hint: None,
            icon: None,
        });
        let words = [
            "new", "tab", "op", "ew", "nt", "own", "page", "in", "a", "wind", "of", "über",
        ];
        let (mut matched, mut missed, mut past_the_limit) = (0, 0, 0);
        for distinct in 1..=words.len() {
            for step in 1..=distinct {
                for length in 1..=40 {
                    let text: Vec<_> = (0..length).map(|i| words[i * step % distinct]).collect();
                    let q = text.join(" ");
                    let counted = action_words(&q);
                    let every: Vec<_> = q
                        .split(|c: char| !c.is_ascii_alphanumeric())
                        .filter(|word| !word.is_empty())
                        .map(|word| (word, 1.0))
                        .collect();
                    for name in &names {
                        let score = fuzzy_score(&q, &counted, name);
                        assert_eq!(
                            score.to_bits(),
                            fuzzy_score(&q, &every, name).to_bits(),
                            "{q:?} {}",
                            name.lower
                        );
                        let hit = score != 0.0;
                        matched += usize::from(hit);
                        missed += usize::from(!hit);
                        past_the_limit += usize::from(hit && counted.len() > COUNTED_WORDS);
                    }
                }
            }
        }
        assert!(
            matched > 1_000 && missed > 1_000 && past_the_limit > 100,
            "{matched} {missed} {past_the_limit}"
        );
    }

    #[test]
    fn action_words_keeps_a_repeated_word_once() {
        assert_eq!(
            action_words(&"new tab ".repeat(25_000)),
            [("new", 25_000.0), ("tab", 25_000.0)]
        );
    }
}
