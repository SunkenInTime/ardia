use std::collections::HashMap;

use parking_lot::Mutex;
use serde_json::Value;

use super::site_settings;

pub const POPUPS: &str = "popups";
pub const NOTIFICATIONS: &str = "notifications";
pub const TRACKED: [&str; 5] = [POPUPS, NOTIFICATIONS, "camera", "microphone", "location"];

type Key = (String, String, String);

#[derive(Default)]
struct Book {
    answers: HashMap<Key, bool>,
}

static BOOK: Mutex<Option<Book>> = Mutex::new(None);

fn with_book<T>(run: impl FnOnce(&mut Book) -> T) -> T {
    let mut guard = BOOK.lock();
    run(guard.get_or_insert_with(Book::default))
}

pub fn rule_answer(rules: &Value, kind: &str) -> Option<bool> {
    value_answer(rules.get(kind)?.get("value")?.as_str()?)
}

fn value_answer(value: &str) -> Option<bool> {
    match value {
        "allow" => Some(true),
        "block" => Some(false),
        _ => None,
    }
}

pub fn note_saved(profile: &str, origin: &str, saved: Option<(&str, &str)>) {
    if site_settings::is_private(profile) {
        return;
    }
    for kind in TRACKED {
        match saved {
            Some((changed, value)) if changed == kind => {
                note(profile, origin, kind, value_answer(value));
            }
            Some(_) => {}
            None => note(profile, origin, kind, None),
        }
    }
}

pub fn note_rules(profile: &str, origin: &str, rules: &Value) {
    let rules = rules.get("settings").unwrap_or(rules);
    if site_settings::is_private(profile) || !rules.is_object() {
        return;
    }
    with_book(|book| {
        for kind in TRACKED {
            let key = (profile.to_owned(), origin.to_owned(), kind.to_owned());
            match rule_answer(rules, kind) {
                Some(answer) => {
                    book.answers.insert(key, answer);
                }
                None => {
                    book.answers.remove(&key);
                }
            }
        }
    });
}

pub fn note(profile: &str, origin: &str, kind: &str, answer: Option<bool>) {
    if site_settings::is_private(profile) {
        let value = match answer {
            Some(true) => "allow",
            Some(false) => "block",
            None => "default",
        };
        site_settings::set_private_choice(profile, origin, kind, value);
        return;
    }
    with_book(|book| {
        let key = (profile.to_owned(), origin.to_owned(), kind.to_owned());
        match answer {
            Some(answer) => {
                book.answers.insert(key, answer);
            }
            None => {
                book.answers.remove(&key);
            }
        }
    });
}

pub fn answer(profile: &str, origin: &str, kind: &str) -> Option<bool> {
    if site_settings::is_private(profile) {
        let rules = Value::Object(site_settings::private_rules(profile, origin, &[kind]));
        let chosen = rules
            .get(kind)
            .and_then(|rule| rule.get("isDefault"))
            .and_then(Value::as_bool)
            == Some(false);
        return chosen.then(|| rule_answer(&rules, kind)).flatten();
    }
    with_book(|book| {
        book.answers
            .get(&(profile.to_owned(), origin.to_owned(), kind.to_owned()))
            .copied()
    })
}

pub fn answers_for(profile: &str, kind: &str) -> Vec<(String, bool)> {
    with_book(|book| {
        book.answers
            .iter()
            .filter(|((owner, _, k), _)| owner == profile && k == kind)
            .map(|((_, origin, _), allowed)| (origin.clone(), *allowed))
            .collect()
    })
}

pub fn all_origins(kind: &str) -> std::collections::HashSet<String> {
    with_book(|book| {
        book.answers
            .keys()
            .filter(|(_, _, k)| k == kind)
            .map(|(_, origin, _)| origin.clone())
            .collect()
    })
}

pub fn forget_profile(profile: &str) {
    with_book(|book| book.answers.retain(|(owner, _, _), _| owner != profile));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_saved_answer_changes_only_its_own_kind_and_never_a_private_window() {
        let (profile, site) = ("saved-test", "https://saved.example");
        note(profile, site, "camera", Some(true));
        note_saved(profile, site, Some((NOTIFICATIONS, "block")));
        assert_eq!(answer(profile, site, NOTIFICATIONS), Some(false));
        assert_eq!(answer(profile, site, "camera"), Some(true));
        note_saved(profile, site, Some((NOTIFICATIONS, "default")));
        assert_eq!(answer(profile, site, NOTIFICATIONS), None);
        note_saved(profile, site, None);
        assert_eq!(answer(profile, site, "camera"), None);
        let private = "incognito:saved-test@saved-base";
        assert!(site_settings::is_private(private));
        note(private, site, "camera", Some(false));
        note_saved(private, site, Some(("camera", "allow")));
        assert_eq!(answer(private, site, "camera"), Some(false));
        note_saved(private, site, None);
        assert_eq!(answer(private, site, "camera"), Some(false));
        forget_profile(profile);
    }

    #[test]
    fn chromium_rules_become_answers() {
        let rules = json!({
            "popups": { "value": "allow", "isDefault": false },
            "notifications": { "value": "ask", "isDefault": true },
        });
        assert_eq!(rule_answer(&rules, POPUPS), Some(true));
        assert_eq!(rule_answer(&rules, NOTIFICATIONS), None);
        note_rules("w10-test-a", "https://a.com", &rules);
        assert_eq!(answer("w10-test-a", "https://a.com", POPUPS), Some(true));
        assert_eq!(answer("w10-test-a", "https://a.com", NOTIFICATIONS), None);
        note_rules(
            "w10-test-a",
            "https://wrapped.com",
            &json!({ "settings": { "notifications": { "value": "block", "isDefault": false } } }),
        );
        assert_eq!(
            answer("w10-test-a", "https://wrapped.com", NOTIFICATIONS),
            Some(false)
        );
        note("w10-test-a", "https://a.com", NOTIFICATIONS, Some(false));
        let mut decided = answers_for("w10-test-a", NOTIFICATIONS);
        decided.sort();
        assert_eq!(
            decided,
            vec![
                ("https://a.com".to_owned(), false),
                ("https://wrapped.com".to_owned(), false)
            ]
        );
        forget_profile("w10-test-a");
        assert_eq!(answer("w10-test-a", "https://a.com", POPUPS), None);
    }

    #[test]
    fn private_answers_live_in_the_private_choices() {
        note("w10-p@Default", "https://b.com", POPUPS, Some(true));
        assert_eq!(answer("w10-p@Default", "https://b.com", POPUPS), Some(true));
        assert_eq!(answer("w10-p@Default", "https://c.com", POPUPS), None);
        note("w10-p@Default", "https://b.com", POPUPS, None);
        assert_eq!(answer("w10-p@Default", "https://b.com", POPUPS), None);
    }
}
