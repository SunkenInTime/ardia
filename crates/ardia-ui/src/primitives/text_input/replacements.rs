use std::ops::Range;

use gpui::{App, Context, SharedString};

use super::{EditKind, TextInput};
use crate::primitives::text_editing::TextServices;

const OPENS: [char; 7] = ['(', '[', '{', '"', '\'', '\u{201C}', '\u{2018}'];
const CLOSES: [char; 13] = [
    ')', ']', '}', '"', '\'', '\u{201D}', '\u{2019}', '.', ',', ';', ':', '!', '?',
];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum ReplacesWords {
    #[default]
    AsSpaceIsTyped,
    WhenAsked,
}

fn capitalized(word: &str) -> String {
    let mut letters = word.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

fn replacement_of(word: &str, table: &[(String, String)]) -> Option<String> {
    let exact = table.iter().find(|(from, _)| from == word);
    exact.map(|(_, to)| to.clone()).or_else(|| {
        let capital = |from: &str| from == from.to_lowercase() && capitalized(from) == word;
        let (_, to) = table.iter().find(|(from, _)| capital(from))?;
        Some(capitalized(to))
    })
}

fn replacement_at(
    text: &str,
    end: usize,
    table: &[(String, String)],
) -> Option<(Range<usize>, String)> {
    let head = text.get(..end)?;
    let run = &head[head.trim_end_matches(|c: char| !c.is_whitespace()).len()..];
    let opened = run.trim_start_matches(OPENS);
    let word = opened.trim_end_matches(CLOSES);
    let start = end - opened.len();
    [(end - run.len(), run), (start, word)]
        .into_iter()
        .find_map(|(start, word)| {
            replacement_of(word, table).map(|to| (start..start + word.len(), to))
        })
}

impl TextInput {
    pub fn exact(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        let mut input = Self::new(placeholder, cx);
        input.keep_words();
        input
    }

    pub fn keep_words(&mut self) {
        self.options.substitutions.replacement = false;
    }

    pub fn replacing_words_when_asked(mut self) -> Self {
        self.options.replaces_words = ReplacesWords::WhenAsked;
        self
    }

    fn replacement_ending_at(&self, end: usize, cx: &App) -> Option<(Range<usize>, String)> {
        if !self.options.substitutions.replacement
            || self.options.secure
            || self.inline.marked().is_some()
        {
            return None;
        }
        replacement_at(&self.text, end, &TextServices::get(cx)?.text_replacements())
    }

    pub(super) fn replacement_before(
        &self,
        typed: &str,
        cx: &App,
    ) -> Option<(Range<usize>, String)> {
        if self.options.replaces_words == ReplacesWords::WhenAsked
            || typed != " "
            || !self.selection.is_empty()
        {
            return None;
        }
        let caret = self.selection.start;
        let (word, to) = self.replacement_ending_at(caret, cx)?;
        let rest = &self.text[word.end..caret];
        Some((word.start..caret, format!("{to}{rest}{typed}")))
    }

    pub fn replace_word_before(&mut self, space: usize, cx: &mut Context<Self>) {
        let Some((word, to)) = self.replacement_ending_at(space, cx) else {
            return;
        };
        let (caret, length) = (self.selection.clone(), self.text.len());
        if caret.start < word.end || !self.edit_as(Some(EditKind::Discrete), word, &to, false, cx) {
            return;
        }
        self.history.undo_to_selection(caret.clone());
        let moved = |at: usize| (at + self.text.len()).saturating_sub(length);
        self.selection = moved(caret.start)..moved(caret.end);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replacement_takes_a_whole_word_and_leaves_addresses_alone() {
        let table = [
            ("omw", "On my way!"),
            ("brb", "be right back"),
            ("iPh", "iPhone"),
            (":)", "\u{1F642}"),
            ("a/b", "both"),
        ]
        .map(|(from, to)| (from.to_owned(), to.to_owned()));
        let replaced = |text: &str| {
            replacement_at(text, text.len(), &table).map(|(word, to)| {
                let mut text = text.to_owned();
                text.replace_range(word, &to);
                text
            })
        };
        for (typed, becomes) in [
            ("omw", "On my way!"),
            ("go omw", "go On my way!"),
            ("(omw)", "(On my way!)"),
            ("omw?", "On my way!?"),
            ("\u{201C}omw,\u{201D}", "\u{201C}On my way!,\u{201D}"),
            ("so :)", "so \u{1F642}"),
            ("a/b", "both"),
            ("Omw", "On my way!"),
            ("Brb", "Be right back"),
        ] {
            assert_eq!(replaced(typed).as_deref(), Some(becomes), "{typed}");
        }
        for kept in [
            "", " ", "go ", "omw.com", "omw/a", "a.omw", "me@omw", "xomw", "omw:8080", "?", "((",
            "BRB", "bRb", "iph", "IPh", "omw/", "@omw",
        ] {
            assert_eq!(replaced(kept), None, "{kept}");
        }
        assert_eq!(replacement_at("omw now", 3, &table).unwrap().0, 0..3);
    }
}
