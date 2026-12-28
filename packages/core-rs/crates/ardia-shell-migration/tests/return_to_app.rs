mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use ardia_shell_migration::names::{self, Direction};
use ardia_shell_migration::{migrate_chromium, return_chromium, Faults, Layout, Outcome, Sealer};
use common::*;
use serde_json::{json, Value};

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    bytes
        .chunks(3)
        .flat_map(|chunk| {
            let word = (0..3).fold(0u32, |w, i| w << 8 | u32::from(*chunk.get(i).unwrap_or(&0)));
            (0..4).map(move |i| match i <= chunk.len() {
                true => ALPHABET[(word >> (18 - 6 * i) & 63) as usize] as char,
                false => '=',
            })
        })
        .collect()
}

fn sealed_key(sealer: &FakeDpapi, key: u8) -> String {
    base64(&[b"DPAPI".as_slice(), &sealer.seal(&[key; 32], "").unwrap()].concat())
}

fn seed(chromium: &Path, key: &str, profiles: &[(&str, &str)]) {
    let state = json!({ "os_crypt": { "encrypted_key": key } });
    write(&chromium.join(names::LOCAL_STATE), &serde_json::to_vec(&state).unwrap());
    for (folder, says) in profiles {
        write(&chromium.join(folder).join("History"), says.as_bytes());
        write(&chromium.join(folder).join("Preferences"), b"{}");
        write(&chromium.join(folder).join("Network/Cookies"), says.as_bytes());
        write(&chromium.join(folder).join("Cache/data_0"), b"cache");
    }
}

fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    tree(root)
        .into_iter()
        .filter(|(path, _)| !path.ends_with('/'))
        .collect()
}

fn key_of(chromium: &Path) -> Value {
    let state: Value = serde_json::from_slice(&fs::read(chromium.join(names::LOCAL_STATE)).unwrap()).unwrap();
    state["os_crypt"]["encrypted_key"].clone()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Older {
    Nothing,
    OwnKey,
    SameKey,
}

struct Case {
    _scratch: Scratch,
    sealer: FakeDpapi,
    layout: Layout,
    target: PathBuf,
    key: String,
}

fn case(name: &str, older: Older) -> Case {
    let scratch = Scratch::new(name);
    let sealer = FakeDpapi::new();
    let local = scratch.0.join("Local");
    let (source, target) = (local.join("Ardia WebUI/Chromium"), local.join("Ardia/User Data"));
    let key = sealed_key(&sealer, 9);
    seed(
        &source,
        &key,
        &[
            ("Ardia default", "web default"),
            ("Ardia p-work", "web work"),
            ("Default", "never used"),
        ],
    );
    if older != Older::Nothing {
        let own = sealed_key(&sealer, 7);
        seed(
            &target,
            if older == Older::SameKey { &key } else { &own },
            &[("Default", "older default"), ("Ardia p-old", "older only")],
        );
    }
    let layout = Layout::back_to_app(&local, false);
    Case {
        _scratch: scratch,
        sealer,
        layout,
        target,
        key,
    }
}

fn says(root: &Path, folder: &str) -> Option<String> {
    fs::read_to_string(root.join(folder).join("Network/Cookies")).ok()
}

fn kept(case: &Case) -> Vec<PathBuf> {
    let folder = case.layout.webui_data.join(Direction::BackToApp.kept_folder());
    fs::read_dir(folder).map_or_else(
        |_| Vec::new(),
        |found| found.map(|entry| entry.unwrap().path()).collect(),
    )
}

#[test]
fn a_new_app_folder_gets_every_web_profile_with_its_key_and_the_default_under_the_apps_name() {
    let case = case("return-fresh", Older::Nothing);
    let before = files(&case.layout.rnw_data);
    let report = return_chromium(&case.layout, &case.sealer, &Faults::default());
    assert_eq!(report.outcome, Outcome::Migrated, "{}", report.to_json());
    assert_eq!(says(&case.target, "Default").as_deref(), Some("web default"));
    assert_eq!(says(&case.target, "Ardia p-work").as_deref(), Some("web work"));
    assert!(!case.target.join("Ardia default").exists());
    assert!(!case.target.join("Default/Cache").exists());
    assert_eq!(key_of(&case.target), json!(case.key));
    assert_eq!(
        files(&case.layout.rnw_data),
        before,
        "the web version's folder stays as it was"
    );
    let after = files(&case.layout.webui_data);
    let again = return_chromium(&case.layout, &case.sealer, &Faults::default());
    assert_eq!(again.outcome, Outcome::AlreadyMigrated);
    assert_eq!(files(&case.layout.webui_data), after);
}

#[test]
fn older_data_in_the_apps_folder_is_kept_aside_with_its_own_key() {
    let case = case("return-older", Older::OwnKey);
    let older = key_of(&case.target);
    let report = return_chromium(&case.layout, &case.sealer, &Faults::default());
    assert_eq!(report.outcome, Outcome::Migrated, "{}", report.to_json());
    assert_eq!(says(&case.target, "Default").as_deref(), Some("web default"));
    assert_eq!(key_of(&case.target), json!(case.key));
    let [aside] = kept(&case).try_into().expect("one folder of older data");
    assert_eq!(says(&aside, "Default").as_deref(), Some("older default"));
    assert_eq!(says(&aside, "Ardia p-old").as_deref(), Some("older only"));
    assert_eq!(key_of(&aside), older);
}

#[test]
fn profiles_the_web_version_got_from_the_app_come_back_as_the_web_version_left_them() {
    let scratch = Scratch::new("return-round-trip");
    let sealer = FakeDpapi::new();
    let local = scratch.0.join("Local");
    let (app, web) = (local.join("Ardia/User Data"), local.join("Ardia WebUI/Chromium"));
    let key = sealed_key(&sealer, 7);
    seed(
        &app,
        &key,
        &[("Default", "before the web version"), ("Ardia p-work", "work before")],
    );
    let there = Layout::standard(&local, &scratch.0.join("Roaming"), false);
    let moved = migrate_chromium(&there, &sealer, &Faults::default());
    assert_eq!(moved.outcome, Outcome::Migrated, "{}", moved.to_json());
    assert_eq!(key_of(&web), json!(key), "both folders have one key");
    for (folder, now) in [
        ("Ardia default", "since the web version"),
        ("Ardia p-work", "work since"),
    ] {
        write(&web.join(folder).join("Network/Cookies"), now.as_bytes());
    }
    let back = Layout::back_to_app(&local, false);
    let report = return_chromium(&back, &sealer, &Faults::default());
    assert_eq!(report.outcome, Outcome::Migrated, "{}", report.to_json());
    assert_eq!(says(&app, "Default").as_deref(), Some("since the web version"));
    assert_eq!(says(&app, "Ardia p-work").as_deref(), Some("work since"));
}

#[test]
fn a_failed_try_never_takes_away_a_profile_that_was_there() {
    for older in [Older::OwnKey, Older::SameKey] {
        for stop in 0..12 {
            for fail in 1..12 {
                let case = case(&format!("return-fail-{older:?}-{stop}-{fail}"), older);
                if stop > 0 {
                    let faults = Faults {
                        crash_at_commit: Some(stop),
                        ..Faults::default()
                    };
                    return_chromium(&case.layout, &case.sealer, &faults);
                }
                let had = says(&case.target, "Default");
                let faults = Faults {
                    fail_at_commit: Some(fail),
                    ..Faults::default()
                };
                return_chromium(&case.layout, &case.sealer, &faults);
                let has = says(&case.target, "Default");
                assert!(
                    had.is_none() || has.is_some(),
                    "{older:?}: {had:?} was gone after stop {stop} and failure {fail}"
                );
            }
        }
    }
}

#[test]
fn a_stop_at_any_step_loses_nothing_and_the_next_start_finishes() {
    for older in [Older::Nothing, Older::OwnKey, Older::SameKey] {
        let mut stops = 0;
        for at in 1.. {
            let case = case(&format!("return-stop-{older:?}-{at}"), older);
            let before = files(&case.layout.rnw_data);
            let faults = Faults {
                crash_at_commit: Some(at),
                ..Faults::default()
            };
            let stopped = return_chromium(&case.layout, &case.sealer, &faults);
            assert_eq!(files(&case.layout.rnw_data), before, "stop {at}");
            if stopped.outcome == Outcome::Migrated {
                break;
            }
            stops += 1;
            let finished = return_chromium(&case.layout, &case.sealer, &Faults::default());
            assert_eq!(finished.outcome, Outcome::Migrated, "stop {at}: {}", finished.to_json());
            assert_eq!(
                says(&case.target, "Default").as_deref(),
                Some("web default"),
                "stop {at}"
            );
            assert_eq!(key_of(&case.target), json!(case.key), "stop {at}");
            assert_eq!(
                finished.counts.key_shared,
                u64::from(older == Older::SameKey),
                "stop {at} was taken for the app's own data"
            );
            if older != Older::Nothing {
                let has = |folder, text| {
                    kept(&case)
                        .iter()
                        .any(|aside| says(aside, folder).as_deref() == Some(text))
                };
                let only = has("Ardia p-old", "older only")
                    || says(&case.target, "Ardia p-old").as_deref() == Some("older only");
                assert!(has("Default", "older default") && only, "{older:?} stop {at}");
            }
        }
        assert!(stops >= 5, "only {stops} steps were stopped");
    }
}

#[test]
fn both_directions_name_profiles_the_other_way_round() {
    for (app, web) in [("Default", "Ardia default"), ("Ardia p-1a2b", "Ardia p-1a2b")] {
        assert_eq!(Direction::ToWebui.profile_folder(app).as_deref(), Some(web));
        assert_eq!(Direction::BackToApp.profile_folder(web).as_deref(), Some(app));
    }
    for never in ["Default", "System Profile", "Guest Profile", "Ardia ", "Profile 1"] {
        assert_eq!(Direction::BackToApp.profile_folder(never), None, "{never}");
    }
}
