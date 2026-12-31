use std::collections::HashSet;

use serde_json::value::RawValue;
use sha2::{Digest, Sha256};

use crate::packer::NetworkRule;
use crate::user_filters::Bisect;

fn split(list: &str) -> Vec<&str> {
    serde_json::from_str::<Vec<&RawValue>>(list)
        .map(|rules| rules.into_iter().map(RawValue::get).collect())
        .unwrap_or_default()
}

fn digest(rule: &str) -> String {
    let hash = Sha256::digest(rule.as_bytes());
    hash.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

pub struct Search {
    rules: Vec<String>,
    exceptions: usize,
    bisect: Bisect,
}

impl Search {
    pub fn new(list: &str) -> Self {
        let (mut rules, others): (Vec<&str>, Vec<&str>) = split(list)
            .into_iter()
            .partition(|rule| rule.contains(r#""type":"ignore-previous-rules""#));
        let exceptions = rules.len();
        rules.extend(others);
        let mut bisect = Bisect::new(rules.len());
        bisect.limit *= 4;
        Self {
            rules: rules.into_iter().map(str::to_owned).collect(),
            exceptions,
            bisect,
        }
    }

    pub fn step(&mut self, compiled: Option<bool>) -> Option<String> {
        if let (Some(compiled), Some(range)) = (compiled, self.bisect.next()) {
            self.bisect.record(range, compiled);
        }
        let range = self.bisect.next()?;
        Some(format!("[{}]", self.rules[range].join(",")))
    }

    pub fn refused(&self) -> Vec<String> {
        self.digests(self.bisect.bad.iter().copied())
    }

    pub fn untested(&self) -> Vec<String> {
        let places = self.bisect.pending.iter().flat_map(Clone::clone);
        self.digests(places.filter(|at| *at >= self.exceptions))
    }

    fn digests(&self, places: impl Iterator<Item = usize>) -> Vec<String> {
        places.map(|at| digest(&self.rules[at])).collect()
    }
}

pub(crate) fn drop_rules(rules: &mut Vec<NetworkRule>, out: &HashSet<&str>) -> usize {
    let before = rules.len();
    rules.retain(|rule| !out.contains(digest(&rule.json).as_str()));
    before - rules.len()
}

pub(crate) fn drop_lines(lines: &mut String, out: &HashSet<&str>) -> usize {
    let mut dropped = 0;
    let mut kept = String::with_capacity(lines.len());
    for (header, group) in lines.lines().filter_map(|line| line.split_once('\t')) {
        let list = format!("[{group}]");
        let mut rules = split(&list);
        let before = rules.len();
        rules.retain(|rule| !out.contains(digest(rule).as_str()));
        dropped += before - rules.len();
        if !rules.is_empty() {
            kept.extend([header, "\t", &rules.join(","), "\n"]);
        }
    }
    *lines = kept;
    dropped
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::io::Write as _;
    use std::path::Path;

    use super::*;
    use crate::phone::{Built, ListText, PhoneList, build, build_without};

    const BAD: &str = r#"{"action":{"type":"block"},"trigger":{"url-filter":"("}}"#;
    const BAD_ALLOW: &str =
        r#"{"action":{"type":"ignore-previous-rules"},"trigger":{"url-filter":"("}}"#;

    fn good(n: usize) -> String {
        format!(r#"{{"action":{{"type":"block"}},"trigger":{{"url-filter":"r{n}[,\"]"}}}}"#)
    }

    fn write_rules(dir: &Path, id: &str, text: &str) {
        let mut encoder =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(text.as_bytes()).unwrap();
        std::fs::write(dir.join(format!("{id}.rules")), encoder.finish().unwrap()).unwrap();
    }

    fn bundled(id: &str) -> PhoneList {
        PhoneList {
            id: id.to_owned(),
            text: ListText::Bundled,
        }
    }

    fn compiles(list: &str) -> bool {
        !list.contains(r#""url-filter":"(""#)
    }

    fn found(list: &str) -> Search {
        let mut search = Search::new(list);
        let mut waiting = search.step(None);
        while let Some(json) = waiting {
            waiting = search.step(Some(compiles(&json)));
        }
        search
    }

    fn left_out(built: &Built, id: &str) -> u64 {
        built.left_out.get(id).copied().unwrap_or_default()
    }

    #[test]
    fn a_search_names_exactly_the_refused_rules_for_every_mix() {
        for count in 1..=7usize {
            for failing in 0u32..1 << count {
                let rules: Vec<String> = (0..count)
                    .map(|n| match failing & 1 << n {
                        0 => good(n),
                        _ => BAD.replace("block", &format!("block{n}")),
                    })
                    .collect();
                let search = found(&format!("[{}]", rules.join(",")));
                let mut refused = search.refused();
                let expected: Vec<String> = rules
                    .iter()
                    .filter(|rule| !compiles(rule))
                    .map(|rule| digest(rule))
                    .collect();
                refused.sort_by_key(|item| expected.iter().position(|other| other == item));
                assert_eq!(refused, expected, "{count} {failing:b}");
                assert!(search.untested().is_empty(), "{count} {failing:b}");
            }
        }
        assert!(split("not json").is_empty());
    }

    #[test]
    fn running_out_of_checks_keeps_healthy_exceptions_and_every_other_lists_rules() {
        let dir = tempfile::tempdir().unwrap();
        let allow = |n: usize| good(n).replace("block", "ignore-previous-rules");
        let ads: String = (0..4000)
            .map(|n| match n % 2 {
                0 => format!("b1\t{}\n", good(n)),
                _ => format!("b1\t{}\n", BAD.replace("block", &format!("block{n}"))),
            })
            .collect();
        let allows: String = (0..60).map(|n| format!("a1\t{}\n", allow(n))).collect();
        write_rules(dir.path(), "ads", &ads);
        write_rules(
            dir.path(),
            "unbreak",
            &format!("{allows}b1\t{}\n", good(3998)),
        );
        let lists = [bundled("ads"), bundled("unbreak")];
        let first = build(Some(dir.path()), &lists);
        let search = found(&first.chunks[0].json);
        let (refused, untested) = (search.refused(), search.untested());
        assert!(!refused.is_empty() && untested.contains(&digest(&good(3998))));

        let gone = (refused.len() + untested.len()) as u64;
        let untested = HashMap::from([("ads".to_owned(), untested)]);
        let clean = build_without(Some(dir.path()), &lists, &refused, &untested);
        assert_eq!(clean.chunks.len(), 2);
        for chunk in &clean.chunks {
            assert!(compiles(&chunk.json));
            assert!((0..60).all(|n| chunk.json.contains(&allow(n))));
        }
        assert_eq!(clean.chunks[1], first.chunks[1]);
        assert_eq!(clean.left_out, HashMap::from([("ads".to_owned(), gone)]));
    }

    #[test]
    fn a_refused_exception_leaves_every_lists_blocks_in_place_and_counts_for_its_own_list() {
        let dir = tempfile::tempdir().unwrap();
        write_rules(
            dir.path(),
            "ads",
            &format!(
                "b1\t{}\nb1\t{BAD}\np1.2.5\t{},{BAD},{}\n",
                good(1),
                good(2),
                good(3)
            ),
        );
        write_rules(
            dir.path(),
            "unbreak",
            &format!("a1\t{BAD_ALLOW}\nb1\t{}\n", good(4)),
        );
        let lists = [bundled("ads"), bundled("unbreak")];
        let first = build(Some(dir.path()), &lists);
        assert!(first.left_out.is_empty());
        assert!(first.chunks.iter().all(|chunk| !compiles(&chunk.json)));

        let chunks = first.chunks.iter();
        let refused: Vec<String> = chunks
            .flat_map(|chunk| found(&chunk.json).refused())
            .collect();
        let every: HashSet<String> = refused.iter().cloned().collect();
        assert_eq!(every, HashSet::from([digest(BAD), digest(BAD_ALLOW)]));

        let none = HashMap::new();
        let clean = build_without(Some(dir.path()), &lists, &refused, &none);
        assert!(clean.chunks.iter().all(|chunk| compiles(&chunk.json)));
        assert_eq!(clean.chunks.len(), first.chunks.len());
        let all: String = clean.chunks.iter().map(|c| c.json.as_str()).collect();
        assert!((1..=4).all(|n| all.contains(&good(n))));
        assert!(all.contains(&format!("{},{}", good(2), good(3))));
        assert_eq!(left_out(&clean, "ads"), 2);
        assert_eq!(left_out(&clean, "unbreak"), 1);
        assert_eq!(
            clean,
            build_without(Some(dir.path()), &lists, &refused, &none),
            "the same refused rules give the same chunk versions"
        );
    }

    #[test]
    fn a_refused_filter_line_is_counted_and_the_rest_of_the_list_stays() {
        let mine = [PhoneList {
            id: "mine".to_owned(),
            text: ListText::Filters("||ads.example^\n||tracker.example^\n".to_owned()),
        }];
        let first = build(None, &mine);
        let rule = split(&first.chunks[0].json)[0].to_owned();
        let clean = build_without(None, &mine, &[digest(&rule)], &HashMap::new());
        assert_eq!(left_out(&clean, "mine"), 1);
        assert_eq!(clean.chunks[0].rule_count + 1, first.chunks[0].rule_count);
        assert!(clean.chunks[0].json.contains("tracker"));
        assert_ne!(clean.chunks[0].version, first.chunks[0].version);
    }
}
