use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use super::*;

const NEEDS_A_YES: &str = "a key changes: this needs the owner's own yes, name the message";
const PLATFORMS: [(&str, Platform); 3] = [
    ("mac", Platform::Mac),
    ("windows", Platform::Windows),
    ("linux", Platform::Linux),
];

type Keys = BTreeMap<String, BTreeMap<String, String>>;
type TextFieldKeys = BTreeMap<String, BTreeSet<String>>;

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Shipped {
    keys: Keys,
    text_fields_first: TextFieldKeys,
    allowed: Allowed,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Allowed {
    keys: Vec<KeyChange>,
    text_fields_first: Vec<TextFieldChange>,
    results: Vec<ResultChange>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KeyChange {
    os: String,
    key: String,
    was: Option<String>,
    now: Option<String>,
    owner_said: String,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TextFieldChange {
    os: String,
    keys: BTreeSet<String>,
    owner_said: String,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResultChange {
    os: String,
    key: String,
    command: String,
    now: String,
    owner_said: String,
}

fn shipped() -> Shipped {
    serde_json::from_str(include_str!("shipped_keys.json")).expect("shipped_keys.json reads")
}

fn label(key: &Shortcut, platform: Platform) -> String {
    let text = key.format(platform);
    if key.modifiers.function && !platform.is_mac() {
        return format!("Fn+{text}");
    }
    text
}

fn default_keys() -> Keys {
    let profiles: Vec<ProfileId> = (1..=PROFILE_SHORTCUTS)
        .map(|n| ProfileId::new(format!("profile-{n}")))
        .collect();
    let keys_on = |platform| {
        let mut keys: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for source in default_sources(platform, &profiles) {
            for key in source.keys {
                let commands = keys.entry(label(&key, platform)).or_default();
                if !commands.contains(&source.id) {
                    commands.push(source.id.clone());
                }
            }
        }
        let joined = |(key, commands): (String, Vec<String>)| (key, commands.join(", "));
        keys.into_iter().map(joined).collect()
    };
    PLATFORMS
        .map(|(os, platform)| (os.to_owned(), keys_on(platform)))
        .into()
}

fn text_field_keys() -> TextFieldKeys {
    let typed_on = |platform| {
        let mut typed = BTreeSet::new();
        for bits in 0..32_u8 {
            let modifiers = Modifiers {
                control: bits & 1 != 0,
                option: bits & 2 != 0,
                shift: bits & 4 != 0,
                command: bits & 8 != 0,
                function: bits & 16 != 0,
            };
            for key in [
                Key::Char('l'),
                Key::Char('2'),
                Key::Char('ö'),
                Key::Up,
                Key::Down,
                Key::Left,
                Key::Right,
                Key::PageUp,
                Key::PageDown,
                Key::Home,
                Key::End,
                Key::ForwardDelete,
                Key::Backspace,
                Key::Tab,
                Key::Enter,
                Key::Escape,
                Key::Space,
                Key::Function(5),
            ] {
                let shortcut = Shortcut::new(key, modifiers);
                if shortcut.text_field_takes_first(platform) {
                    typed.insert(label(&shortcut, platform));
                }
            }
        }
        typed
    };
    PLATFORMS
        .map(|(os, platform)| (os.to_owned(), typed_on(platform)))
        .into()
}

fn problems(shipped: &Shipped, keys: &Keys, text_fields: &TextFieldKeys) -> Vec<String> {
    let allowed = &shipped.allowed;
    let named = (allowed.keys.iter().map(|change| &change.os))
        .chain(allowed.text_fields_first.iter().map(|change| &change.os))
        .chain(allowed.results.iter().map(|change| &change.os));
    let mut found: Vec<String> = named
        .filter(|os| PLATFORMS.iter().all(|(known, _)| known != os))
        .map(|os| format!("allowed names {os}, which isn't mac, windows or linux"))
        .collect();
    if !found.is_empty() {
        return found;
    }
    let mut expected = shipped.clone();
    let mut said = |what: String, owner_said: &str| {
        let (time, place) = owner_said.split_once(", ").unwrap_or_default();
        if time.trim().is_empty() || place.trim().is_empty() {
            found.push(format!("{what}: {NEEDS_A_YES}"));
        }
    };
    for change in &shipped.allowed.keys {
        said(format!("{} {}", change.os, change.key), &change.owner_said);
        let keys = expected.keys.entry(change.os.clone()).or_default();
        let was = match change.now.clone() {
            Some(now) => keys.insert(change.key.clone(), now),
            None => keys.remove(&change.key),
        };
        assert_eq!(was, change.was, "{} {}", change.os, change.key);
    }
    for change in &shipped.allowed.text_fields_first {
        said(format!("{} text fields", change.os), &change.owner_said);
        let typed = expected.text_fields_first.entry(change.os.clone());
        typed.or_default().extend(change.keys.clone());
    }
    for change in &shipped.allowed.results {
        said(format!("{} {}", change.os, change.key), &change.owner_said);
        assert_eq!(
            shipped.keys[&change.os].get(&change.key),
            Some(&change.command)
        );
        assert!(!change.now.is_empty(), "{} {}", change.os, change.key);
        assert_eq!(
            keys[&change.os].get(&change.key),
            Some(&change.command),
            "{} {} no longer runs what its allowed result is about",
            change.os,
            change.key
        );
    }
    for (os, _) in PLATFORMS {
        let (was, now) = (&expected.keys[os], &keys[os]);
        let changed: BTreeSet<&String> = was.keys().chain(now.keys()).collect();
        for key in changed {
            let (was, now) = (was.get(key), now.get(key));
            if was != now {
                let ran = |command: Option<&String>| command.map_or("nothing", |c| c).to_owned();
                let (was, now) = (ran(was), ran(now));
                found.push(format!("{os} {key} ran {was}, now {now}: {NEEDS_A_YES}"));
            }
        }
        for key in expected.text_fields_first[os].symmetric_difference(&text_fields[os]) {
            found.push(format!(
                "{os} {key} in a text field, typed or shortcut: {NEEDS_A_YES}"
            ));
        }
    }
    found
}

#[test]
fn no_default_key_changes_without_the_owners_yes() {
    let found = problems(&shipped(), &default_keys(), &text_field_keys());
    assert!(found.is_empty(), "\n{}\n", found.join("\n"));
}

#[test]
fn every_kind_of_key_change_is_refused() {
    let mut list = shipped();
    let (keys, typed) = (default_keys(), text_field_keys());
    assert_eq!(problems(&list, &keys, &typed), Vec::<String>::new());
    let refused = |list: &Shipped, change: &dyn Fn(&mut Keys, &mut TextFieldKeys)| {
        let (mut keys, mut typed) = (keys.clone(), typed.clone());
        change(&mut keys, &mut typed);
        let found = problems(list, &keys, &typed);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].ends_with(NEEDS_A_YES), "{found:?}");
    };
    for (os, _) in PLATFORMS {
        refused(&list, &|keys, _| {
            keys.get_mut(os)
                .unwrap()
                .insert("F13".into(), "stop".into());
        });
        refused(&list, &|keys, _| {
            keys.get_mut(os).unwrap().pop_first();
        });
        refused(&list, &|keys, _| {
            *keys.get_mut(os).unwrap().values_mut().next().unwrap() = "other".into();
        });
        refused(&list, &|_, typed| {
            typed.get_mut(os).unwrap().insert("F13".into());
        });
    }
    refused(&list, &|_, typed| {
        typed.get_mut("mac").unwrap().pop_first();
    });
    list.allowed.text_fields_first[0].owner_said.clear();
    refused(&list, &|_, _| {});
}

#[test]
fn an_allowed_change_names_a_real_system_and_where_the_owner_said_yes() {
    let (keys, typed) = (default_keys(), text_field_keys());
    let refused = |change: &dyn Fn(&mut Allowed)| {
        let mut list = shipped();
        change(&mut list.allowed);
        let found = problems(&list, &keys, &typed);
        assert_eq!(found.len(), 1, "{found:?}");
        found[0].clone()
    };
    let unknown = "allowed names linxu, which isn't mac, windows or linux";
    assert_eq!(
        refused(&|allowed| allowed.keys[0].os = "linxu".into()),
        unknown
    );
    assert_eq!(
        refused(&|allowed| allowed.text_fields_first[0].os = "linxu".into()),
        unknown
    );
    assert_eq!(
        refused(&|allowed| allowed.results[0].os = "linxu".into()),
        unknown
    );
    for without_place in ["", "2026-12-22 16:55 IST", "2026-12-22 16:55 IST, "] {
        let found = refused(&|allowed| allowed.keys[0].owner_said = without_place.into());
        assert!(found.ends_with(NEEDS_A_YES), "{found}");
    }
}

#[test]
#[should_panic(expected = "no longer runs what its allowed result is about")]
fn an_allowed_result_is_about_the_command_its_key_runs_now() {
    let list = shipped();
    let mut keys = default_keys();
    let change = &list.allowed.results[0];
    let shipped_keys = keys.get_mut(&change.os).unwrap();
    shipped_keys.insert(change.key.clone(), "newWindow".into());
    problems(&list, &keys, &text_field_keys());
}

#[test]
fn the_function_key_is_part_of_every_label() {
    let mut key = Shortcut::new(Key::Char('t'), Modifiers::COMMAND);
    for (_, platform) in PLATFORMS {
        key.modifiers.function = false;
        let plain = label(&key, platform);
        key.modifiers.function = true;
        assert_ne!(label(&key, platform), plain);
    }
}
