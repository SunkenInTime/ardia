use super::*;
use crate::persistence::test_support::refusing_to_settle;

pub(super) fn no_space() -> PersistError {
    io::Error::from(io::ErrorKind::StorageFull).into()
}

fn next_start(dir: &DataDir) -> DataDir {
    DataDir::new(dir.root())
}

fn the_guard_fires_again(dir: &DataDir) -> GuardNote {
    let folder = dir.root().join(RECOVERY_FOLDER).join("20261222-081600");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("launch-look.json"), b"{}").unwrap();
    JUST_SET_ASIDE
}

#[test]
fn a_session_that_couldnt_be_written_is_tried_again_even_if_the_guard_fires_again() {
    for fires_again in [true, false] {
        let (_folder, dir) = data_dir();
        put_aside(&dir, STAMP, b"set aside");
        let failed = prepare_with(&dir, JUST_SET_ASIDE, |_| {
            assert!(dir.exists(TRIED), "the note comes before the session");
            Err(no_space())
        });
        assert!(failed.is_err());
        assert!(!dir.exists(TRIED) && !dir.exists(SESSION));
        let note = if fires_again {
            the_guard_fires_again(&dir)
        } else {
            UNFINISHED
        };
        assert!(prepare(&next_start(&dir), note).unwrap());
        assert_eq!(saved_session(&dir).unwrap(), b"set aside");
    }
}

#[test]
fn a_note_that_may_not_be_on_disk_doesnt_use_up_the_try() {
    let (_folder, dir) = data_dir();
    put_aside(&dir, STAMP, b"set aside");
    assert!(refusing_to_settle(TRIED, || prepare(&dir, JUST_SET_ASIDE)).is_err());
    assert!(!dir.exists(TRIED) && !dir.exists(SESSION));
    let note = the_guard_fires_again(&dir);
    assert!(prepare(&next_start(&dir), note).unwrap());
    assert_eq!(saved_session(&dir).unwrap(), b"set aside");
}

#[test]
fn a_note_that_cant_be_cleared_either_stops_only_a_try_after_the_guard_fires_again() {
    for fires_again in [true, false] {
        let (_folder, dir) = data_dir();
        put_aside(&dir, STAMP, b"set aside");
        let failed = prepare_with(&dir, JUST_SET_ASIDE, |_| {
            assert!(dir.fence().close(Duration::from_secs(1)));
            Err(no_space())
        });
        assert!(failed.is_err());
        assert!(dir.exists(TRIED));
        let note = if fires_again {
            the_guard_fires_again(&dir)
        } else {
            UNFINISHED
        };
        assert_eq!(prepare(&next_start(&dir), note).unwrap(), !fires_again);
        assert_eq!(dir.exists(SESSION), !fires_again);
    }
}

#[test]
fn a_session_in_place_after_a_failed_flush_opens_unloaded_and_keeps_its_note() {
    let (_folder, dir) = data_dir();
    put_aside(&dir, STAMP, SAVED.as_bytes());
    let rescued = refusing_to_settle(SESSION, || {
        open(dir.clone(), LoadOptions::default(), Some(JUST_SET_ASIDE)).unwrap()
    });
    assert!(matches!(rescued.problem, Some(PersistError::Io(_))));
    assert!(rescued.tabs_unloaded);
    let state = rescued.store.snapshot();
    assert!(!addresses(&state).is_empty() && !shows_a_saved_page(&state));
    assert!(state.tabs.values().all(|tab| !tab.page.has_page()));
    assert!(!state.settings.restore_tabs_unloaded);
    assert!(dir.exists(TRIED));
    rescued
        .store
        .shutdown_by(std::time::Instant::now() + Duration::from_secs(20));

    let dir = next_start(&dir);
    dir.remove(SESSION).unwrap();
    assert!(prepare_with(&dir, UNFINISHED, |_| Err(no_space())).is_err());
    assert!(dir.exists(TRIED));
}

#[test]
fn a_usual_start_that_cant_clear_an_old_note_opens_its_tabs_as_usual() {
    let (_folder, dir) = data_dir();
    dir.write_atomic(SESSION, SAVED.as_bytes()).unwrap();
    fs::create_dir(dir.root().join(TRIED)).unwrap();
    let opened = open(dir, LoadOptions::default(), Some(SETTLED)).unwrap();
    assert!(opened.problem.is_some());
    assert!(!opened.tabs_unloaded);
}
