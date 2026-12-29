mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use serde_json::{json, Value};
use shell_migration::names::{self, Direction};
use shell_migration::{migrate_chromium, return_chromium, Faults, Layout, Outcome, Sealer};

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
    write(
        &chromium.join(names::LOCAL_STATE),
        &serde_json::to_vec(&state).unwrap(),
    );
    for (folder, says) in profiles {
        write(&chromium.join(folder).join("History"), says.as_bytes());
        write(&chromium.join(folder).join("Preferences"), b"{}");
        write(
            &chromium.join(folder).join("Network/Cookies"),
            says.as_bytes(),
        );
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
    let state: Value =
        serde_json::from_slice(&fs::read(chromium.join(names::LOCAL_STATE)).unwrap()).unwrap();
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
    let (source, target) = (
        local.join("Ardia WebUI/Chromium"),
        local.join("Ardia/User Data"),
    );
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
    let folder = case
        .layout
        .webui_data
        .join(Direction::BackToApp.kept_folder());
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
    assert_eq!(
        says(&case.target, "Default").as_deref(),
        Some("web default")
    );
    assert_eq!(
        says(&case.target, "Ardia p-work").as_deref(),
        Some("web work")
    );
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
    assert_eq!(
        says(&case.target, "Default").as_deref(),
        Some("web default")
    );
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
    let (app, web) = (
        local.join("Ardia/User Data"),
        local.join("Ardia WebUI/Chromium"),
    );
    let key = sealed_key(&sealer, 7);
    seed(
        &app,
        &key,
        &[
            ("Default", "before the web version"),
            ("Ardia p-work", "work before"),
        ],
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
    assert_eq!(
        says(&app, "Default").as_deref(),
        Some("since the web version")
    );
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
            assert_eq!(
                finished.outcome,
                Outcome::Migrated,
                "stop {at}: {}",
                finished.to_json()
            );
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
                assert!(
                    has("Default", "older default") && only,
                    "{older:?} stop {at}"
                );
            }
        }
        assert!(stops >= 5, "only {stops} steps were stopped");
    }
}

#[test]
fn both_directions_name_profiles_the_other_way_round() {
    for (app, web) in [
        ("Default", "Ardia default"),
        ("Ardia p-1a2b", "Ardia p-1a2b"),
    ] {
        assert_eq!(Direction::ToWebui.profile_folder(app).as_deref(), Some(web));
        assert_eq!(
            Direction::BackToApp.profile_folder(web).as_deref(),
            Some(app)
        );
    }
    for never in [
        "Default",
        "System Profile",
        "Guest Profile",
        "Ardia ",
        "Profile 1",
    ] {
        assert_eq!(Direction::BackToApp.profile_folder(never), None, "{never}");
    }
}

fn staged(case: &Case) -> bool {
    fs::read(case.layout.webui_data.join(Direction::BackToApp.progress())).is_ok_and(|bytes| {
        serde_json::from_slice::<Value>(&bytes).unwrap()["staged"] == json!(true)
    })
}

type Opened = (Vec<Option<String>>, Option<bool>);

fn opened(case: &Case) -> Opened {
    let state = case.target.join(names::LOCAL_STATE);
    let has_web_key = state
        .exists()
        .then(|| key_of(&case.target) == json!(case.key));
    let folders = ["Default", "Ardia p-work", "Ardia p-old"];
    (
        folders.map(|folder| says(&case.target, folder)).to_vec(),
        has_web_key,
    )
}

#[test]
fn a_stopped_copy_is_finished_without_reading_the_web_versions_folder_again() {
    let everything = [Older::Nothing, Older::OwnKey, Older::SameKey];
    for (older, gone) in everything.into_iter().flat_map(|older| {
        ["Ardia WebUI/Chromium/Ardia p-work", "Ardia WebUI"].map(|gone| (older, gone))
    }) {
        let mut resumed = 0;
        for at in 1.. {
            let case = case(
                &format!("return-unreadable-{older:?}-{}-{at}", gone.len()),
                older,
            );
            let faults = Faults {
                crash_at_commit: Some(at),
                ..Faults::default()
            };
            let stopped = return_chromium(&case.layout, &case.sealer, &faults);
            if stopped.outcome == Outcome::Migrated {
                break;
            }
            if !staged(&case) {
                continue;
            }
            resumed += 1;
            fs::remove_dir_all(case.layout.rnw_data.parent().unwrap().join(gone)).unwrap();
            let finished = return_chromium(&case.layout, &case.sealer, &Faults::default());
            assert_eq!(
                finished.outcome,
                Outcome::Migrated,
                "{older:?} without {gone}, stop {at}: {}",
                finished.to_json()
            );
            for (folder, text) in [("Default", "web default"), ("Ardia p-work", "web work")] {
                assert_eq!(
                    says(&case.target, folder).as_deref(),
                    Some(text),
                    "{older:?} without {gone}, stop {at}"
                );
            }
        }
        assert!(resumed >= 3, "only {resumed} copies were resumed");
    }
}

fn without_the_kept_list(case: &Case) {
    let path = case.layout.webui_data.join(Direction::BackToApp.progress());
    if let Ok(bytes) = fs::read(&path) {
        let mut progress: Value = serde_json::from_slice(&bytes).unwrap();
        let fields = progress.as_object_mut().unwrap();
        fields.remove("kept");
        fields.remove("key_lost");
        fs::write(&path, serde_json::to_vec(&progress).unwrap()).unwrap();
    }
}

fn after_the_copy(older: Older) -> Opened {
    let whole = case(&format!("return-after-{older:?}"), older);
    return_chromium(&whole.layout, &whole.sealer, &Faults::default());
    opened(&whole)
}

fn stopped_at(case: &Case, stop: usize) -> bool {
    let faults = Faults {
        crash_at_commit: Some(stop),
        ..Faults::default()
    };
    return_chromium(&case.layout, &case.sealer, &faults).outcome != Outcome::Migrated
}

#[test]
fn a_failed_resume_opens_everything_from_before_the_copy_or_everything_after_it() {
    for (older, old_format) in [Older::Nothing, Older::OwnKey, Older::SameKey]
        .into_iter()
        .flat_map(|older| [(older, false), (older, true)])
    {
        let before = opened(&case(&format!("return-before-{older:?}"), older));
        let after = after_the_copy(older);
        let (mut put_back, mut brought_over) = (0, 0);
        for stop in 0.. {
            let mut stopped = true;
            for fail in 1.. {
                let name = format!("{older:?}-{old_format}-{stop}-{fail}");
                let case = case(&format!("return-whole-{name}"), older);
                stopped = stop == 0 || stopped_at(&case, stop);
                if !stopped {
                    break;
                }
                if old_format {
                    without_the_kept_list(&case);
                }
                let faults = Faults {
                    fail_at_commit: Some(fail),
                    ..Faults::default()
                };
                let failed = return_chromium(&case.layout, &case.sealer, &faults);
                let now = opened(&case);
                put_back += usize::from(now == before);
                brought_over += usize::from(now == after);
                assert!(
                    now == before || now == after,
                    "{name}: {now:?} {}",
                    failed.to_json()
                );
                let finished = return_chromium(&case.layout, &case.sealer, &Faults::default());
                assert_eq!(opened(&case), after, "{name}: {}", finished.to_json());
                if failed.outcome == Outcome::Migrated {
                    break;
                }
            }
            if !stopped {
                break;
            }
        }
        assert!(
            put_back > 0 && brought_over > 0,
            "{older:?}: {put_back} put back, {brought_over} brought over"
        );
    }
}

#[test]
fn an_undo_that_is_stopped_anywhere_is_finished_by_the_next_start() {
    for older in [Older::Nothing, Older::OwnKey, Older::SameKey] {
        let before = opened(&case(&format!("return-undo-before-{older:?}"), older));
        let after = after_the_copy(older);
        let mut in_between = 0;
        for stop in [0, 7] {
            for fail in 1.. {
                let mut failed = Outcome::Failed;
                for undo in 1..8 {
                    let name = format!("{older:?}-{stop}-{fail}-{undo}");
                    let case = case(&format!("return-undo-{name}"), older);
                    if stop > 0 {
                        assert!(stopped_at(&case, stop), "{name}");
                    }
                    let faults = Faults {
                        fail_at_commit: Some(fail),
                        crash_in_rollback_at: Some(undo),
                        ..Faults::default()
                    };
                    failed = return_chromium(&case.layout, &case.sealer, &faults).outcome;
                    let now = opened(&case);
                    in_between += usize::from(now != before && now != after);
                    let finished = return_chromium(&case.layout, &case.sealer, &Faults::default());
                    assert_eq!(opened(&case), after, "{name}: {}", finished.to_json());
                    assert_eq!(finished.counts.skipped(), 0, "{name}");
                }
                if failed == Outcome::Migrated {
                    break;
                }
            }
        }
        assert!(
            in_between >= 3,
            "{older:?}: only {in_between} undos stopped in between"
        );
    }
}

#[test]
fn an_undo_never_takes_the_web_versions_key_for_the_original_one() {
    let before = opened(&case("return-key-before", Older::OwnKey));
    let mut undone = 0;
    for stop in 1.. {
        let case = case(&format!("return-key-{stop}"), Older::OwnKey);
        if !stopped_at(&case, stop) {
            break;
        }
        let path = case.layout.webui_data.join(Direction::BackToApp.progress());
        if !staged(&case) || key_of(&case.target) != json!(case.key) {
            continue;
        }
        let folder = case
            .layout
            .webui_data
            .join(Direction::BackToApp.kept_folder());
        fs::create_dir(folder.join("User Data-0")).unwrap();
        fs::copy(
            case.target.join(names::LOCAL_STATE),
            folder.join("User Data-0").join(names::LOCAL_STATE),
        )
        .unwrap();
        let mut progress: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        progress["kept"]
            .as_array_mut()
            .unwrap()
            .insert(0, json!("User Data-0"));
        fs::write(&path, serde_json::to_vec(&progress).unwrap()).unwrap();
        let faults = Faults {
            fail_at_commit: Some(1),
            ..Faults::default()
        };
        return_chromium(&case.layout, &case.sealer, &faults);
        if opened(&case).0 == before.0 {
            undone += 1;
            assert_eq!(opened(&case), before, "stop {stop}");
        }
    }
    assert!(undone > 0);
}

#[test]
fn a_key_that_was_not_there_before_the_copy_is_gone_after_an_undo() {
    let after = after_the_copy(Older::Nothing);
    let mut undone = 0;
    for stop in 1.. {
        let mut stopped = true;
        for fail in 1.. {
            let case = case(&format!("return-no-key-{stop}-{fail}"), Older::Nothing);
            stopped = stopped_at(&case, stop);
            let live = case.target.join("Default");
            if !stopped || !case.target.join(names::LOCAL_STATE).exists() || live.exists() {
                break;
            }
            write(&live.join("Network/Cookies"), b"made in between");
            let faults = Faults {
                fail_at_commit: Some(fail),
                ..Faults::default()
            };
            let failed = return_chromium(&case.layout, &case.sealer, &faults);
            let (folders, key) = opened(&case);
            if failed.outcome == Outcome::Migrated || folders == after.0 {
                break;
            }
            undone += 1;
            let name = format!("stop {stop}, failure {fail}: {}", failed.to_json());
            assert_eq!(
                folders,
                [Some("made in between".to_string()), None, None],
                "{name}"
            );
            assert_eq!(key, None, "{name}");
            return_chromium(&case.layout, &case.sealer, &Faults::default());
            assert_eq!(opened(&case), after, "{name}");
        }
        if !stopped {
            break;
        }
    }
    assert!(undone > 1, "only {undone} copies were undone");
}

#[test]
fn a_resumed_copy_still_says_that_the_key_was_unreadable() {
    let mut resumed = 0;
    for at in 1.. {
        let case = case(&format!("return-unreadable-key-{at}"), Older::Nothing);
        let state = json!({ "os_crypt": { "encrypted_key": base64(b"DPAPInot sealed here") } });
        let path = case.layout.rnw_chromium.join(names::LOCAL_STATE);
        fs::write(path, serde_json::to_vec(&state).unwrap()).unwrap();
        let faults = Faults {
            crash_at_commit: Some(at),
            ..Faults::default()
        };
        let stopped = return_chromium(&case.layout, &case.sealer, &faults);
        if stopped.outcome != Outcome::Failed {
            break;
        }
        resumed += usize::from(staged(&case));
        let finished = return_chromium(&case.layout, &case.sealer, &Faults::default());
        assert_eq!(finished.outcome, Outcome::MigratedWithSkips, "stop {at}");
        assert_eq!(finished.counts.key_unreadable, 1, "stop {at}");
    }
    assert!(resumed > 0);
}
