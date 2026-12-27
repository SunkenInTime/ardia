use super::*;
use crate::actions::Action;
use crate::ids::ProfileId;
use crate::persistence::session::unlisted::UNLISTED_PROFILES;
use crate::store::BrowserStore;
use serde_json::Value;

const WAIT: Duration = Duration::from_secs(20);
#[cfg(windows)]
const LONG_LOCK: Lock = whole_file;
#[cfg(unix)]
const LONG_LOCK: Lock = no_access;

struct Computer(tempfile::TempDir);

fn name_on_disk(folder: &str) -> String {
    folder.replace("Profile ", "Ardia ")
}

fn listing(profiles: &[(&str, &str)]) -> Value {
    let mut doc: Value = serde_json::from_str(&session("saved")).unwrap();
    for (id, data) in profiles {
        doc["profiles"][id] =
            json!({"id": id, "name": id, "color": "plum", "createdAt": 0, "dataId": data});
        doc["profileOrder"].as_array_mut().unwrap().push(json!(id));
    }
    doc
}

fn delete(store: &BrowserStore, id: &str) {
    let profile = ProfileId::new(id);
    store.dispatch(Action::DeleteProfile { profile }).unwrap();
}

fn change(store: &BrowserStore, mark: &str) {
    let mark = mark.into();
    store.dispatch(Action::SetSyncMark { mark }).unwrap();
}

fn end_run(store: BrowserStore, release: Release, saves: bool) {
    if saves {
        release();
        assert!(store.flush(WAIT));
        drop(store);
    } else {
        drop(store);
        release();
    }
}

impl Computer {
    fn new(noted_before: Option<&str>) -> Self {
        let computer = Computer(tempfile::tempdir().unwrap());
        let mut newer = listing(&[("kept", "kept")]);
        newer["orphanedProfileData"] = json!(["old", "other"]);
        newer["profileDataToDelete"] = json!([
            {"profile": "old", "data": "old", "name": "old", "wholeFolder": true},
            {"profile": "other", "data": "other", "name": "other", "wholeFolder": true},
        ]);
        let older = listing(&[
            ("kept", "kept"),
            ("old", "old"),
            ("again", "again"),
            ("idle", "idle"),
            ("twin", "kept"),
        ]);
        let backup = json!({"backupAt": NOW, "session": older});
        fs::write(computer.path(SESSION), newer.to_string()).unwrap();
        fs::write(computer.path(BACKUP), backup.to_string()).unwrap();
        if let Some(text) = noted_before {
            fs::write(computer.path(UNLISTED_PROFILES), text).unwrap();
        }
        fs::create_dir_all(computer.path("Chromium").join("Default")).unwrap();
        computer
    }

    fn path(&self, name: &str) -> std::path::PathBuf {
        self.0.path().join(name)
    }

    fn uses(&self, id: &str) {
        fs::create_dir_all(self.path("Chromium").join(format!("Ardia {id}"))).unwrap();
    }

    fn open(&self) -> BrowserStore {
        let mut data =
            DataDir::new(self.0.path()).with_profile_folders(self.path("Chromium"), name_on_disk);
        data.locks = LockWait {
            held: HELD,
            pause: Arc::new(|_| {}),
        };
        BrowserStore::open(data, LoadOptions::default()).unwrap().0
    }

    fn open_locked(&self) -> (BrowserStore, Release) {
        let release = LONG_LOCK(&self.path(SESSION));
        let store = self.open();
        assert!(store.snapshot().profiles.contains_key("idle"));
        (store, release)
    }
}

#[test]
fn a_profile_used_during_a_long_lock_is_listed_at_the_next_start() {
    let runs = [false, true].into_iter().flat_map(|first_saves| {
        [None, Some(false), Some(true)].map(|second_saves| (first_saves, second_saves))
    });
    let cases = runs.flat_map(|(first_saves, second_saves)| {
        [None, Some("{ cut")].map(|noted| (first_saves, second_saves, noted))
    });
    for case in cases {
        let (first_saves, second_saves, noted_before) = case;
        let computer = Computer::new(noted_before);
        let (store, release) = computer.open_locked();
        for id in ["made", "gone"] {
            store
                .dispatch(Action::CreateProfileAs {
                    id: ProfileId::new(id),
                    name: id.into(),
                    color: None,
                    icon: None,
                })
                .unwrap();
        }
        assert!(!store.flush(WAIT), "{case:?}");
        for id in ["old", "kept", "made", "gone"] {
            computer.uses(id);
        }
        delete(&store, "gone");
        end_run(store, release, first_saves);
        if let Some(saves) = second_saves {
            let (store, release) = computer.open_locked();
            computer.uses("again");
            change(&store, "second");
            end_run(store, release, saves);
        }
        let never_saved = !first_saves && second_saves != Some(true);

        if computer.path(UNLISTED_PROFILES).exists() {
            let release = LONG_LOCK(&computer.path(UNLISTED_PROFILES));
            let store = computer.open();
            let state = store.snapshot();
            assert!(state.persisted.deletions_wait, "{case:?}");
            let notes = &state.persisted.data_to_delete;
            let owed = notes.iter().any(|note| note.data == "old");
            assert_ne!(owed, state.profiles.contains_key("old"), "{case:?}");
            change(&store, "unread");
            end_run(store, release, true);
        }

        for start in ["first", "after a crash before the next save"] {
            let state = computer.open().snapshot();
            let lists = |id: &str| state.profiles.contains_key(id);
            assert!(lists("old") && lists("made"), "{case:?}, {start}");
            assert!(
                second_saves.is_none() || lists("again"),
                "{case:?}, {start}"
            );
            assert_eq!(lists("gone"), !first_saves, "{case:?}, {start}");
            let owed = |data: &str| {
                let persisted = &state.persisted;
                let orphaned = persisted.orphaned_profile_data.iter().any(|d| d == data);
                orphaned || persisted.data_to_delete.iter().any(|d| d.data == data)
            };
            assert!(!owed("old"), "{case:?}, {start}");
            if never_saved {
                assert!(!lists("idle") && !lists("twin"), "{case:?}, {start}");
                assert!(owed("other"), "{case:?}, {start}");
            }
        }

        let store = computer.open();
        delete(&store, "old");
        assert!(store.flush(WAIT), "{case:?}");
        assert_eq!(
            fs::read_to_string(computer.path(UNLISTED_PROFILES))
                .ok()
                .as_deref(),
            noted_before,
            "{case:?}"
        );
        drop(store);
        let state = computer.open().snapshot();
        assert!(!state.profiles.contains_key("old"), "{case:?}");
        assert!(state.profiles.contains_key("made"), "{case:?}");
    }
}

#[test]
fn noted_profiles_that_cannot_be_removed_are_tried_again_without_a_new_session_write() {
    let computer = Computer::new(None);
    let (store, release) = computer.open_locked();
    end_run(store, release, false);
    let noted = computer.path(UNLISTED_PROFILES);
    let store = computer.open();
    fs::remove_file(&noted).unwrap();
    fs::create_dir(&noted).unwrap();
    change(&store, "saved");
    let (tell, told) = std::sync::mpsc::channel();
    store.when_session_saved(move |saved| tell.send(saved).unwrap());
    assert_eq!(told.recv_timeout(WAIT), Ok(true));
    assert!(!store.flush(WAIT));
    let error = store.last_save_error().unwrap();
    assert!(error.starts_with("unlisted profiles: "), "{error}");
    let writes = store.session_writes();
    fs::remove_dir(&noted).unwrap();
    fs::write(&noted, "{}").unwrap();
    assert!(store.flush(WAIT));
    assert!(!noted.exists());
    assert_eq!(store.session_writes(), writes);
    assert_eq!(store.last_save_error(), None);
}

#[test]
fn earlier_deletions_wait_for_a_complete_list_of_reused_profiles() {
    let old = listing(&[("old", "old")])["profiles"]["old"].clone();
    let repaired = json!({"version": 1, "profiles": {"old": old}}).to_string();
    let unusable = [
        "{ cut".to_owned(),
        json!([]).to_string(),
        json!({"version": 1}).to_string(),
        json!({"version": 1, "profiles": []}).to_string(),
        json!({"version": 2, "profiles": {}}).to_string(),
        json!({"version": "bad", "profiles": {}}).to_string(),
        json!({"version": 1, "profiles": {"old": null}}).to_string(),
        json!({"version": 1, "profiles": {"other": old}}).to_string(),
        json!({"version": 1, "profiles": {"old": {"id": "old", "name": "old", "dataId": "old/"}}})
            .to_string(),
        json!({"version": 1, "profiles": {"old/": {"id": "old/", "name": "old"}}}).to_string(),
        json!({"version": 1, "profiles": {"old": {"id": "old", "name": "old", "dataId": 3}}})
            .to_string(),
    ];
    for text in unusable {
        for (save, locked) in [(false, false), (true, false), (false, true), (true, true)] {
            let computer = Computer::new(Some(&text));
            computer.uses("old");
            if locked {
                let (store, release) = computer.open_locked();
                computer.uses("again");
                end_run(store, release, false);
            }
            let path = computer.path(UNLISTED_PROFILES);
            let store = computer.open();
            assert!(store.snapshot().persisted.deletions_wait, "{text}");
            assert_eq!(
                store.snapshot().profiles.contains_key("again"),
                locked,
                "{text}"
            );
            if save {
                change(&store, "other change");
                assert!(store.flush(WAIT));
            }
            drop(store);
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
            assert!(computer.open().snapshot().persisted.deletions_wait);
            fs::write(&path, &repaired).unwrap();
            let state = computer.open().snapshot();
            assert!(!state.persisted.deletions_wait);
            assert!(state.profiles.contains_key("old"));
            assert!(
                state
                    .persisted
                    .data_to_delete
                    .iter()
                    .all(|d| d.data != "old")
            );
        }
    }
    for empty in [None, Some(r#"{"version":1,"profiles":{}}"#)] {
        let state = Computer::new(empty).open().snapshot();
        assert!(!state.persisted.deletions_wait);
        assert!(
            state
                .persisted
                .data_to_delete
                .iter()
                .any(|d| d.data == "old")
        );
    }
}

#[test]
fn a_newer_builds_noted_profiles_are_left_alone() {
    let newer = json!({"version": 2, "profiles": []}).to_string();
    let computer = Computer::new(Some(&newer));
    let (store, release) = computer.open_locked();
    computer.uses("old");
    drop(store);
    release();
    let store = computer.open();
    delete(&store, "kept");
    assert!(store.flush(WAIT));
    let left = fs::read_to_string(computer.path(UNLISTED_PROFILES)).unwrap();
    assert_eq!(left, newer);
}
