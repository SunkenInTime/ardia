include!(concat!(env!("OUT_DIR"), "/keyword_phrases.rs"));

pub fn phrases(id: &str) -> Option<&'static [&'static str]> {
    PHRASES
        .iter()
        .find(|(known, _)| *known == id)
        .map(|(_, phrases)| *phrases)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrases_keep_the_old_keyword_lists() {
        assert_eq!(
            phrases("general.defaultBrowser"),
            Some(&["default", "set as default", "links"][..])
        );
        assert_eq!(
            phrases("general.language").and_then(|list| list.last()),
            Some(&"中文")
        );
        assert!(phrases("nope").is_none());
        assert!(PHRASES.len() > 150);
        assert!(PHRASES.iter().map(|(_, list)| list.len()).sum::<usize>() > 1400);
    }

    #[test]
    fn the_built_table_is_the_json_in_order() {
        let parsed =
            crate::settings::keyword_phrase_table::parse(include_str!("keyword_phrases.json"))
                .unwrap();
        assert_eq!(parsed.len(), PHRASES.len());
        for ((id, list), (built_id, built)) in parsed.iter().zip(PHRASES) {
            assert_eq!(id, built_id);
            assert_eq!(list, built);
        }
    }
}
