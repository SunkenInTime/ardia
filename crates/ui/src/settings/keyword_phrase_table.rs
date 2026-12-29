use std::collections::HashSet;
use std::fmt;

use serde::de::{Deserialize, Deserializer, Error, MapAccess, Visitor};

struct Table(Vec<(String, Vec<String>)>);

struct UniqueIds;

impl<'de> Visitor<'de> for UniqueIds {
    type Value = Table;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a map from each setting id to its keyword phrases")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Table, A::Error> {
        let mut seen = HashSet::new();
        let mut table = Vec::with_capacity(map.size_hint().unwrap_or(0));
        while let Some((id, phrases)) = map.next_entry::<String, Vec<String>>()? {
            if !seen.insert(id.clone()) {
                return Err(A::Error::custom(format!("{id} is listed twice")));
            }
            if phrases.is_empty() || phrases.iter().any(|phrase| phrase.trim().is_empty()) {
                return Err(A::Error::custom(format!(
                    "{id} needs at least one phrase and no blank ones"
                )));
            }
            table.push((id, phrases));
        }
        Ok(Table(table))
    }
}

impl<'de> Deserialize<'de> for Table {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Table, D::Error> {
        deserializer.deserialize_map(UniqueIds)
    }
}

pub fn parse(source: &str) -> Result<Vec<(String, Vec<String>)>, serde_json::Error> {
    serde_json::from_str::<Table>(source).map(|table| table.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_around_the_colon_is_the_same_catalog() {
        let table = parse("{\n  \"general.blockAds\" : [\"ads\"],\n  \"general.language\":[\"locale\", \"中文\"]\n}\n").unwrap();
        assert_eq!(
            table,
            [
                ("general.blockAds".to_owned(), vec!["ads".to_owned()]),
                (
                    "general.language".to_owned(),
                    vec!["locale".to_owned(), "中文".to_owned()]
                ),
            ]
        );
    }

    #[test]
    fn an_id_spelled_twice_with_an_escape_is_rejected() {
        let escaped_dot = format!("{}u002e", char::from(92));
        let source = format!(
            r#"{{"general.blockAds": ["ads"], "general{escaped_dot}blockAds": ["blocker"]}}"#
        );
        assert!(!source.contains("general.blockAds\": [\"blocker"));
        let error = parse(&source).unwrap_err().to_string();
        assert!(
            error.contains("general.blockAds is listed twice"),
            "{error}"
        );
    }

    #[test]
    fn an_empty_list_or_blank_phrase_is_rejected() {
        assert!(parse(r#"{"general.blockAds": []}"#).is_err());
        assert!(parse(r#"{"general.blockAds": ["ads", "  "]}"#).is_err());
    }

    #[test]
    fn a_missing_comma_is_rejected() {
        assert!(parse("{\"a\": [\"x\"]\n \"b\": [\"y\"]}").is_err());
    }
}
