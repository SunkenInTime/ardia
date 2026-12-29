use serde::Deserialize;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextFragment {
    pub prefix: Option<String>,
    pub start: String,
    pub end: Option<String>,
    pub suffix: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionContext {
    pub selected: String,
    pub before: String,
    pub after: String,
    pub page_text: String,
}

const MAX_EXACT_WORDS: usize = 10;
const RANGE_WORDS: usize = 3;
const MAX_CONTEXT_WORDS: usize = 5;

fn normalize(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn words_of(s: &str) -> Vec<String> {
    s.split_whitespace().map(str::to_owned).collect()
}

fn has_multiple_matches(haystack: &str, needle: &str) -> bool {
    let Some(first_char) = needle.chars().next() else {
        return false;
    };
    let Some(first_match) = haystack.find(needle) else {
        return false;
    };
    haystack[first_match + first_char.len_utf8()..].contains(needle)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn word_end(s: &str) -> &str {
    let start = s
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word(*c))
        .last()
        .map_or(s.len(), |(i, _)| i);
    &s[start..]
}

fn word_start(s: &str) -> &str {
    let end = s
        .char_indices()
        .find(|(_, c)| !is_word(*c))
        .map_or(s.len(), |(i, _)| i);
    &s[..end]
}

fn to_word_boundaries(context: &SelectionContext) -> SelectionContext {
    let selected = &context.selected;
    let head = if selected.chars().next().is_some_and(is_word) {
        word_end(&context.before)
    } else {
        ""
    };
    let tail = if selected.chars().next_back().is_some_and(is_word) {
        word_start(&context.after)
    } else {
        ""
    };
    SelectionContext {
        selected: format!("{head}{selected}{tail}"),
        before: context.before[..context.before.len() - head.len()].to_owned(),
        after: context.after[tail.len()..].to_owned(),
        page_text: context.page_text.clone(),
    }
}

fn split_blocks(selected: &str) -> Vec<String> {
    selected
        .split('\n')
        .map(normalize)
        .filter(|b| !b.is_empty())
        .collect()
}

fn non_empty(s: String) -> Option<String> {
    (!s.is_empty()).then_some(s)
}

pub fn choose_text_fragment(context: &SelectionContext) -> Option<TextFragment> {
    let SelectionContext {
        selected,
        before,
        after,
        page_text,
    } = to_word_boundaries(context);
    let blocks = split_blocks(&selected);
    if blocks.is_empty() {
        return None;
    }
    let page = normalize(&page_text).to_lowercase();
    let is_repeated = |text: &str| has_multiple_matches(&page, &text.to_lowercase());
    let all: Vec<String> = blocks.iter().flat_map(|b| words_of(b)).collect();
    let before_words = words_of(&before);
    let after_words = words_of(&after);

    if blocks.len() == 1 && all.len() <= MAX_EXACT_WORDS {
        let start = all.join(" ");
        if !is_repeated(&start) {
            return Some(TextFragment {
                start,
                ..TextFragment::default()
            });
        }
        let mut n = 1;
        loop {
            let prefix = before_words[before_words.len().saturating_sub(n)..].join(" ");
            let suffix = after_words[..n.min(after_words.len())].join(" ");
            let exhausted =
                n >= MAX_CONTEXT_WORDS || n >= before_words.len().max(after_words.len());
            let joined = [prefix.as_str(), start.as_str(), suffix.as_str()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            if exhausted || !is_repeated(&joined) {
                return Some(TextFragment {
                    prefix: non_empty(prefix),
                    start,
                    end: None,
                    suffix: non_empty(suffix),
                });
            }
            n += 1;
        }
    }
    let first = words_of(&blocks[0]);
    let last = words_of(&blocks[blocks.len() - 1]);
    let most = if blocks.len() == 1 {
        all.len() / 2
    } else {
        first.len().min(last.len())
    };
    let mut n = RANGE_WORDS.min(most);
    while n < most && is_repeated(&first[..n].join(" ")) {
        n += 1;
    }
    let start = first[..n].join(" ");
    let end = last[last.len() - n..].join(" ");
    if !is_repeated(&start) || before_words.is_empty() {
        return Some(TextFragment {
            start,
            end: Some(end),
            ..TextFragment::default()
        });
    }
    Some(TextFragment {
        prefix: Some(before_words[before_words.len().saturating_sub(RANGE_WORDS)..].join(" ")),
        start,
        end: Some(end),
        suffix: None,
    })
}

fn encode_term(s: &str) -> String {
    let mut out = String::new();
    for byte in s.bytes() {
        match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn text_directive(fragment: &TextFragment) -> String {
    let parts: Vec<String> = [
        fragment
            .prefix
            .as_deref()
            .filter(|p| !p.is_empty())
            .map(|p| format!("{}-", encode_term(p))),
        Some(encode_term(&fragment.start)).filter(|s| !s.is_empty()),
        fragment
            .end
            .as_deref()
            .filter(|e| !e.is_empty())
            .map(encode_term),
        fragment
            .suffix
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|s| format!("-{}", encode_term(s))),
    ]
    .into_iter()
    .flatten()
    .collect();
    format!("text={}", parts.join(","))
}

pub fn with_text_fragment(url: &str, fragment: &TextFragment) -> String {
    let (base, mut reference) = match url.find('#') {
        Some(hash) => (&url[..hash], &url[hash + 1..]),
        None => (url, ""),
    };
    if let Some(directive) = reference.find(":~:") {
        reference = &reference[..directive];
    }
    format!("{base}#{reference}:~:{}", text_directive(fragment))
}

pub const SELECTION_CONTEXT_SCRIPT: &str = r#"(() => {
  const sel = getSelection();
  if (!sel || sel.isCollapsed || !sel.rangeCount) return post("result", "null");
  const range = sel.getRangeAt(0);
  const block = (node) => {
    let el = node.nodeType === 1 ? node : node.parentElement;
    while (el && el !== document.body && !/^(block|list-item|table|table-cell|flex|grid)$/.test(getComputedStyle(el).display)) el = el.parentElement;
    return el || document.body;
  };
  const text = (from, to) => {
    const r = document.createRange();
    try { r.setStart(...from); r.setEnd(...to); } catch (e) { return ""; }
    return r.toString();
  };
  const startBlock = block(range.startContainer), endBlock = block(range.endContainer);
  post("result", JSON.stringify({
    selected: sel.toString(),
    before: text([startBlock, 0], [range.startContainer, range.startOffset]),
    after: text([range.endContainer, range.endOffset], [endBlock, endBlock.childNodes.length]),
    pageText: (document.body.innerText || "").slice(0, 3000000),
  }));
})()"#;

pub const HAS_SELECTION_SCRIPT: &str =
    "post(\"result\", JSON.stringify(!!String(getSelection() || \"\").trim()))";

pub fn link_to_selection(url: &str, context: &SelectionContext) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http:") || lower.starts_with("https:")) {
        return None;
    }
    let fragment = choose_text_fragment(context)?;
    Some(crate::omnibox::url::clean_url(&with_text_fragment(
        url, &fragment,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn multiple_matches_agree_with_counting_at_character_boundaries(
            haystack in prop_oneof!["[abé中😀]{0,40}", "(?s:.{0,40})"],
            needle in "[abé中😀]{0,5}",
            start in any::<prop::sample::Index>(),
            length in 1..6usize,
        ) {
            let derived: String = haystack
                .chars()
                .skip(start.index(haystack.chars().count() + 1))
                .take(length)
                .collect();
            for (haystack, needle) in [
                (haystack.as_str(), needle.as_str()),
                (haystack.as_str(), derived.as_str()),
                ("😀😀😀", "😀😀"),
                ("abé", "é"),
                ("ab", ""),
            ] {
                let count = haystack
                    .char_indices()
                    .filter(|&(index, _)| haystack[index..].starts_with(needle))
                    .count();
                prop_assert_eq!(
                    has_multiple_matches(haystack, needle),
                    !needle.is_empty() && count > 1,
                );
            }
        }
    }

    fn context(selected: &str, before: &str, after: &str, page: &str) -> SelectionContext {
        SelectionContext {
            selected: selected.into(),
            before: before.into(),
            after: after.into(),
            page_text: page.into(),
        }
    }

    #[test]
    fn a_unique_short_selection_is_its_own_start() {
        let picked = choose_text_fragment(&context(
            "quick brown",
            "The ",
            " fox",
            "The quick brown fox",
        ));
        assert_eq!(
            picked,
            Some(TextFragment {
                start: "quick brown".into(),
                ..TextFragment::default()
            })
        );
    }

    #[test]
    fn a_partial_word_grows_to_the_whole_word() {
        let picked = choose_text_fragment(&context(
            "uick bro",
            "The q",
            "wn fox",
            "The quick brown fox",
        ))
        .expect("fragment");
        assert_eq!(picked.start, "quick brown");
    }

    #[test]
    fn a_repeated_selection_takes_context_until_it_is_unique() {
        let page = "one cat sat here and two cat sat there";
        let picked = choose_text_fragment(&context("cat", "and two ", " sat there", page))
            .expect("fragment");
        assert_eq!(picked.prefix.as_deref(), Some("two"));
        assert_eq!(picked.start, "cat");
        assert_eq!(picked.suffix.as_deref(), Some("sat"));
    }

    #[test]
    fn a_long_selection_becomes_a_range() {
        let words: Vec<String> = (0..20).map(|n| format!("w{n}")).collect();
        let selected = words.join(" ");
        let picked =
            choose_text_fragment(&context(&selected, "", "", &selected)).expect("fragment");
        assert_eq!(picked.start, "w0 w1 w2");
        assert_eq!(picked.end.as_deref(), Some("w17 w18 w19"));
        assert_eq!(picked.prefix, None);
    }

    #[test]
    fn an_empty_selection_has_no_fragment() {
        assert_eq!(choose_text_fragment(&context(" \n ", "", "", "x")), None);
    }

    #[test]
    fn the_directive_replaces_an_old_one_and_keeps_the_anchor() {
        let fragment = TextFragment {
            prefix: Some("a-b".into()),
            start: "hello world".into(),
            end: Some("bye".into()),
            suffix: Some("c".into()),
        };
        assert_eq!(
            with_text_fragment("https://x.example/p#top:~:text=old", &fragment),
            "https://x.example/p#top:~:text=a%2Db-,hello%20world,bye,-c"
        );
        assert_eq!(
            with_text_fragment("https://x.example/p", &fragment),
            "https://x.example/p#:~:text=a%2Db-,hello%20world,bye,-c"
        );
    }
}
