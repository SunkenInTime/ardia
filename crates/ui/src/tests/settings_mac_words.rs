use std::path::{Path, PathBuf};

use super::us_english_copy::{is_copy, sources, string_literals};
use crate::platform_copy::{MAC_ONLY_WORDS, mac_only_words_in};

const FOLDERS: [&str; 3] = ["settings", "report", "theme_editor"];

const NOT_READ: [(&str, &str); 2] = [
    (
        "settings/whats_sent.json",
        "the list under What's sent still describes what a Mac sends, and correcting it for Windows and Linux is a change of its own",
    ),
    (
        "settings/keyword_phrases.json",
        "words people type into the search field, which Settings never shows",
    ),
];

const MAC_WORDS: [&str; 11] = [
    "Mac",
    "Macs",
    "macOS",
    "Low Power Mode",
    "Option",
    "Return",
    "Finder",
    "Touch ID",
    "Dock",
    "menu bar",
    "View ›",
];

const SHOWN_ONLY_ON_A_MAC: [(&str, &str); 11] = [
    (
        "settings/automations/calendar.rs",
        "Ardia isn't allowed to read your calendars.",
    ),
    ("settings/automations/calendar.rs", "Open System Settings"),
    (
        "settings/engines.rs",
        "Websites can use the passkeys saved on this Mac",
    ),
    ("settings/engines.rs", "Passkeys aren't set up on this Mac."),
    (
        "settings/engines.rs",
        "Allow Ardia to use the passkeys saved on this Mac",
    ),
    (
        "settings/engines.rs",
        "Off. Turn Ardia on in System Settings",
    ),
    ("settings/engines.rs", "Open System Settings"),
    ("settings/panes/shortcut_fields.rs", "Finder"),
    ("settings/sync_sheets.rs", "iCloud Drive"),
    (
        "settings/sync_sheets.rs",
        "Turn on iCloud Drive in System Settings",
    ),
    ("settings/sync_sheets.rs", "Open iCloud Settings"),
];

fn names_a_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

fn mac_words(text: &str) -> bool {
    !mac_only_words_in(text).is_empty() || MAC_WORDS.iter().any(|word| names_a_word(text, word))
}

fn in_a_mac_arm(before: &str) -> bool {
    let before = before.trim_end();
    let before = before.strip_suffix('{').unwrap_or(before).trim_end();
    let Some(before) = before.strip_suffix("=>") else {
        return false;
    };
    let arm = before.rfind(['{', '}', ',', ';']).map_or(0, |at| at + 1);
    let pattern = before[arm..].split(" if ").next().unwrap_or_default();
    pattern.trim() == "Platform::Mac"
}

fn mac_copy(relative: &str, source: &str) -> Vec<String> {
    string_literals(source)
        .into_iter()
        .filter(|(at, text)| {
            is_copy(text)
                && mac_words(text)
                && !source[..*at].trim_end().ends_with(".keys(")
                && !in_a_mac_arm(&source[..*at])
                && !SHOWN_ONLY_ON_A_MAC
                    .iter()
                    .any(|(file, start)| *file == relative && text.starts_with(start))
        })
        .map(|(at, text)| {
            let line = source[..at].matches('\n').count() + 1;
            format!("{relative}:{line}: {text}")
        })
        .collect()
}

#[test]
fn settings_reports_and_the_theme_editor_name_mac_things_only_on_a_mac() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![root.join("theme_editor.rs")];
    for folder in FOLDERS {
        sources(&root.join(folder), &mut files);
    }
    assert!(files.len() > 40, "only {} source files", files.len());
    let found: Vec<String> = files
        .iter()
        .flat_map(|file| {
            let relative = file
                .strip_prefix(&root)
                .expect("under src")
                .to_string_lossy()
                .replace('\\', "/");
            mac_copy(
                &relative,
                &std::fs::read_to_string(file).expect("a source file reads"),
            )
        })
        .collect();
    assert!(
        found.is_empty(),
        "Windows and Linux show these Mac words; pick the text with a `match platform`:\n{}",
        found.join("\n")
    );
}

#[test]
fn the_mac_word_guard_reads_copy_and_skips_mac_arms_search_words_and_tests() {
    let source = concat!(
        "fn a() { t(\"Pauses tabs in Low Power Mode.\"); }\n",
        "fn b(p: Platform) { match p { Platform::Mac => \"Hold Option.\", _ => \"Hold Alt.\" } }\n",
        "fn c(p: Platform) { match p { Platform::Mac | Platform::Linux => \"Press Return.\" } }\n",
        "fn d(p: Platform) { match p { Platform::Mac if x => { \"Shown in Finder\" } } }\n",
        "fn e() { row().keys(\"Mac macOS\"); }\n",
        "fn f() { t(\"Hidden with View › Hide\"); t(\"Options and Returned items\"); }\n",
        "fn g(p: Platform) { match p { Platform::Windows => \"Saved on this Mac\" } }\n",
        "#[cfg(test)]\nmod tests { fn h() { t(\"this Mac\"); } }\n",
    );
    assert_eq!(
        mac_copy("settings/a.rs", source),
        [
            "settings/a.rs:1: Pauses tabs in Low Power Mode.",
            "settings/a.rs:3: Press Return.",
            "settings/a.rs:6: Hidden with View › Hide",
            "settings/a.rs:7: Saved on this Mac",
        ]
    );
    for word in MAC_ONLY_WORDS {
        assert!(mac_words(word), "{word}");
    }
}

fn files_without_rust(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("the source folder reads") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            files_without_rust(&path, out);
        } else if path.extension().is_none_or(|ext| ext != "rs") {
            out.push(path);
        }
    }
}

#[test]
fn every_text_file_the_mac_word_guard_does_not_read_is_named_with_its_reason() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    for folder in FOLDERS {
        files_without_rust(&root.join(folder), &mut files);
    }
    files.sort();
    let mut named: Vec<PathBuf> = NOT_READ.iter().map(|(file, _)| root.join(file)).collect();
    named.sort();
    assert_eq!(files, named, "the guard leaves these out: {NOT_READ:#?}");
}
