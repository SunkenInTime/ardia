use std::sync::OnceLock;

const EMOJI_TSV: &str = include_str!("emoji.tsv");

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmojiEntry {
    pub emoji: &'static str,
    pub name: &'static str,
    name_words: String,
    words: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmojiSection {
    pub title: &'static str,
    pub emoji: Vec<EmojiEntry>,
}

fn fold_char(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' => 'a',
        'ç' | 'Ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' | 'È' | 'É' | 'Ê' | 'Ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'Ì' | 'Í' | 'Î' | 'Ï' => 'i',
        'ñ' | 'Ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' => 'o',
        'ù' | 'ú' | 'û' | 'ü' | 'Ù' | 'Ú' | 'Û' | 'Ü' => 'u',
        'ý' | 'ÿ' | 'Ý' => 'y',
        other => other,
    }
}

pub fn fold(text: &str) -> String {
    text.chars()
        .filter(|c| !('\u{0300}'..='\u{036f}').contains(c))
        .map(fold_char)
        .flat_map(char::to_lowercase)
        .collect()
}

fn words_of(text: &str) -> String {
    let folded: String = fold(text)
        .chars()
        .map(|c| if matches!(c, '.' | ',' | ':') { ' ' } else { c })
        .collect();
    format!(" {folded}")
}

pub fn emoji_sections() -> &'static [EmojiSection] {
    static SECTIONS: OnceLock<Vec<EmojiSection>> = OnceLock::new();
    SECTIONS.get_or_init(|| {
        let mut sections: Vec<EmojiSection> = Vec::new();
        for line in EMOJI_TSV.lines().filter(|line| !line.is_empty()) {
            let mut parts = line.split('\t');
            let emoji = parts.next().unwrap_or_default();
            match (parts.next(), sections.last_mut()) {
                (None, _) => sections.push(EmojiSection {
                    title: emoji,
                    emoji: Vec::new(),
                }),
                (Some(name), Some(section)) => section.emoji.push(EmojiEntry {
                    emoji,
                    name,
                    name_words: words_of(name),
                    words: format!(" {}", fold(parts.next().unwrap_or_default())),
                }),
                (Some(_), None) => {}
            }
        }
        sections
    })
}

pub fn search_terms(query: &str) -> Vec<String> {
    fold(query)
        .trim()
        .split(|c: char| c.is_whitespace() || matches!(c, '.' | ',' | ':'))
        .filter(|term| !term.is_empty())
        .map(str::to_owned)
        .collect()
}

fn has_terms(words: &str, terms: &[String]) -> bool {
    terms.iter().all(|term| words.contains(&format!(" {term}")))
}

pub fn matches_terms(text: &str, terms: &[String]) -> bool {
    has_terms(&words_of(text), terms)
}

pub fn search_emoji(terms: &[String]) -> Vec<&'static EmojiEntry> {
    let mut by_word = Vec::new();
    let mut by_name = Vec::new();
    let mut by_keyword = Vec::new();
    for section in emoji_sections() {
        for entry in &section.emoji {
            let padded = format!("{} ", entry.name_words);
            if terms
                .iter()
                .all(|term| padded.contains(&format!(" {term} ")))
            {
                by_word.push(entry);
            } else if has_terms(&entry.name_words, terms) {
                by_name.push(entry);
            } else if has_terms(&format!("{}{}", entry.name_words, entry.words), terms) {
                by_keyword.push(entry);
            }
        }
    }
    by_word.extend(by_name);
    by_word.extend(by_keyword);
    by_word
}

fn bare(icon: &str) -> String {
    icon.replace('\u{fe0f}', "")
}

pub fn same_icon(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a == b || bare(a) == bare(b),
        (None, None) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_match_the_old_data() {
        let sections = emoji_sections();
        assert_eq!(sections.len(), 9);
        assert_eq!(sections[0].title, "Smileys");
        assert_eq!(sections[0].emoji[0].emoji, "😀");
        assert_eq!(sections[0].emoji[0].name, "grinning face");
    }

    #[test]
    fn every_tsv_row_lands_in_its_section_in_order() {
        let sections = emoji_sections();
        let counts: Vec<(&str, usize)> = sections
            .iter()
            .map(|section| (section.title, section.emoji.len()))
            .collect();
        assert_eq!(
            counts,
            [
                ("Smileys", 166),
                ("People", 363),
                ("Animals & Nature", 152),
                ("Food & Drink", 133),
                ("Activities", 85),
                ("Travel & Places", 218),
                ("Objects", 261),
                ("Symbols", 223),
                ("Flags", 269),
            ]
        );
        let rebuilt = sections.iter().flat_map(|section| {
            std::iter::once(section.title.to_owned()).chain(
                section
                    .emoji
                    .iter()
                    .map(|entry| format!("{}\t{}", entry.emoji, entry.name)),
            )
        });
        let mut rows = 0;
        for (line, prefix) in EMOJI_TSV.lines().zip(rebuilt) {
            rows += 1;
            assert!(
                line == prefix || line.starts_with(&format!("{prefix}\t")),
                "{line:?} lost its fields as {prefix:?}"
            );
        }
        assert_eq!(rows, EMOJI_TSV.lines().count());
        assert_eq!(rows, 1879);
        let last = sections.last().and_then(|section| section.emoji.last());
        assert_eq!(last.map(|entry| entry.name), Some("flag: wales"));
        let cat = sections
            .iter()
            .flat_map(|section| &section.emoji)
            .find(|entry| entry.emoji == "🐈")
            .map(|entry| entry.words.clone());
        assert!(cat.is_some_and(|words| words.contains(" pet")));
    }

    #[test]
    fn whole_word_name_matches_rank_first() {
        let found = search_emoji(&search_terms("Cat"));
        assert!(!found.is_empty());
        assert!(found[0].name.split(' ').any(|word| word == "cat"));
        assert!(search_emoji(&search_terms("zzqqxx")).is_empty());
    }

    #[test]
    fn terms_fold_case_accents_and_punctuation() {
        assert_eq!(search_terms("  Café, Au:Lait "), vec!["cafe", "au", "lait"]);
        assert!(matches_terms("house.fill Home", &search_terms("hou")));
        assert!(!matches_terms("house.fill Home", &search_terms("ouse")));
    }

    #[test]
    fn variation_selectors_do_not_change_identity() {
        assert!(same_icon(Some("❤️"), Some("❤")));
        assert!(!same_icon(Some("❤"), None));
        assert!(same_icon(None, None));
    }

    #[test]
    fn the_phones_show_every_emoji_in_the_picker_as_it_is() {
        use ardia_browsing_core::icon_face::{IconFace, icon_face};
        let picker: Vec<&str> = emoji_sections()
            .iter()
            .flat_map(|section| section.emoji.iter().map(|entry| entry.emoji))
            .collect();
        assert!(picker.len() > 1_800);
        for emoji in picker {
            assert_eq!(icon_face(emoji), Some(IconFace::Emoji(emoji.to_owned())));
        }
    }
}
