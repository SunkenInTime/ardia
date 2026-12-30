pub(super) const COUNTED_WORDS: usize = 8;

pub(super) struct QueryToken {
    pub(super) raw: String,
    pub(super) spaced: String,
    pub(super) is_word: bool,
    pub(super) at_least_3_chars: bool,
    pub(super) times: f64,
}

impl QueryToken {
    pub(super) fn new(word: &str, times: f64) -> Self {
        Self {
            raw: word.to_owned(),
            spaced: format!(" {word}"),
            is_word: is_word(word),
            at_least_3_chars: word.chars().count() >= 3,
            times,
        }
    }
}

pub(super) fn is_word(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

pub(super) fn count_words<'a>(words: impl Iterator<Item = &'a str>) -> Vec<(&'a str, f64)> {
    let mut counted: Vec<(&str, f64)> = Vec::new();
    for word in words {
        let mut known = counted.iter_mut().take(COUNTED_WORDS);
        match known.find(|(seen, _)| *seen == word) {
            Some((_, times)) => *times += 1.0,
            None => counted.push((word, 1.0)),
        }
    }
    counted
}

#[cfg(test)]
mod tests;
