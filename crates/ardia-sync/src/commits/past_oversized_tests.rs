use std::path::Path;
use std::sync::Arc;

use crate::settings_commit_tests::{CappedReads, engine, pend_a_bulk_scope_change};
use crate::store::{OpenError, SyncStore, store_root};
use crate::{Durable, RealFs, SyncEngine, SyncState};

const CAP: u64 = 64 * 1024;

struct Grown {
    data: tempfile::TempDir,
    folder: tempfile::TempDir,
    fs: Arc<CappedReads>,
}

fn path(dir: &tempfile::TempDir) -> String {
    dir.path().to_string_lossy().into_owned()
}

fn generations(data: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(store_root(data))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with('g'))
        .collect();
    names.sort();
    names
}

fn grown_past_the_limit() -> Grown {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let fs = CappedReads::uncapped();
    let on = engine(data.path(), fs.clone());
    on.turn_on(&path(&folder)).unwrap();
    pend_a_bulk_scope_change(&on);
    on.save();
    {
        let mut inner = on.inner.lock();
        let made = inner.writer.with_store(|store, at| store.compact(at));
        inner.writer.regenerated(made).unwrap();
    }
    drop(on);
    fs.lower_to(CAP);
    Grown { data, folder, fs }
}

fn stuck(grown: &Grown) -> Arc<SyncEngine> {
    let stuck = engine(grown.data.path(), grown.fs.clone());
    let status = stuck.status();
    assert_eq!(status.state, SyncState::Stalled);
    let error = status.error.unwrap();
    assert!(error.contains("grown past what Ardia loads"), "{error}");
    assert!(error.contains("snapshot.nns is"), "{error}");
    assert!(!stuck.enabled());
    stuck
}

fn works_and_survives_a_relaunch(grown: &Grown, on: Arc<SyncEngine>, folder: &str) {
    assert!(on.enabled());
    on.run_cycle_now(false, false);
    assert_eq!(on.status().state, SyncState::Updated);
    let device = on.doc.lock().device_id.clone();
    drop(on);
    let again = engine(grown.data.path(), grown.fs.clone());
    assert_eq!(generations(grown.data.path()).len(), 1);
    assert!(again.enabled());
    let doc = again.doc.lock().clone();
    assert_eq!(doc.folder.as_deref(), Some(folder));
    assert_eq!(doc.device_id, device);
    drop(doc);
    again.stop_checked(false).unwrap();
    assert!(!again.enabled());
}

#[test]
fn sync_can_be_turned_on_again_over_a_state_too_big_to_load() {
    let _quiet = ardia_telemetry::test_client::quiet_unless_counting();
    let grown = grown_past_the_limit();
    let stuck = stuck(&grown);
    let fresh = tempfile::tempdir().unwrap();
    stuck.turn_on(&path(&fresh)).unwrap();
    works_and_survives_a_relaunch(&grown, stuck, &path(&fresh));
}

#[test]
fn a_recovery_phrase_joins_again_over_a_state_too_big_to_load() {
    let _quiet = ardia_telemetry::test_client::quiet_unless_counting();
    let other_data = tempfile::tempdir().unwrap();
    let shared = tempfile::tempdir().unwrap();
    let other = engine(other_data.path(), CappedReads::uncapped());
    other.turn_on(&path(&shared)).unwrap();
    other.run_cycle_now(false, false);
    let phrase = other.recovery_words().unwrap().join(" ");

    let grown = grown_past_the_limit();
    let stuck = stuck(&grown);
    stuck.enter_phrase(&path(&shared), &phrase).unwrap();
    works_and_survives_a_relaunch(&grown, stuck, &path(&shared));
}

#[test]
fn a_state_too_big_to_load_stays_until_a_new_setup_is_saved() {
    let _quiet = ardia_telemetry::test_client::quiet_unless_counting();
    let grown = grown_past_the_limit();
    let root = store_root(grown.data.path());
    let before = generations(grown.data.path());
    let snapshot = root.join(&before[0]).join("snapshot.nns");
    let bytes = std::fs::read(&snapshot).unwrap();
    for _ in 0..3 {
        drop(stuck(&grown));
    }
    let stuck = stuck(&grown);
    for _ in 0..2 {
        grown.fs.lower_to(64);
        assert!(stuck.turn_on(&path(&grown.folder)).is_err());
        assert!(!stuck.enabled());
        assert!(stuck.inner.lock().writer.handle().is_none());
        assert_eq!(generations(grown.data.path()), before);
        assert_eq!(std::fs::read(&snapshot).unwrap(), bytes);
        drop(RealFs.lock(&root.join("LOCK")).unwrap());
    }
    grown.fs.lower_to(CAP);
    stuck.turn_on(&path(&grown.folder)).unwrap();
    works_and_survives_a_relaunch(&grown, stuck, &path(&grown.folder));
}

#[test]
fn the_reported_747_mb_state_no_longer_keeps_sync_off() {
    const REPORTED: u64 = 747_717_362;
    let _quiet = ardia_telemetry::test_client::quiet_unless_counting();
    let grown = grown_past_the_limit();
    grown.fs.lower_to(RealFs.read_cap());
    let generation = generations(grown.data.path()).remove(0);
    let snapshot = store_root(grown.data.path())
        .join(generation)
        .join("snapshot.nns");
    let file = std::fs::File::options()
        .write(true)
        .open(&snapshot)
        .unwrap();
    file.set_len(REPORTED).unwrap();
    drop(file);

    let stuck = stuck(&grown);
    let error = stuck.status().error.unwrap();
    assert!(
        error.contains("747717362 bytes, over the 268435456 a sync file may be"),
        "{error}"
    );
    let fresh = tempfile::tempdir().unwrap();
    stuck.turn_on(&path(&fresh)).unwrap();
    assert_eq!(stuck.recovery_words().unwrap().len(), 24);
    works_and_survives_a_relaunch(&grown, stuck, &path(&fresh));
    assert!(!snapshot.exists());
}

#[test]
fn turning_recovered_sync_off_twice_says_so_while_the_disk_has_not_confirmed_it() {
    let _quiet = ardia_telemetry::test_client::quiet_unless_counting();
    let grown = grown_past_the_limit();
    let on = stuck(&grown);
    on.turn_on(&path(&grown.folder)).unwrap();
    let root = store_root(grown.data.path());
    grown.fs.confirm_only_the_state_now_in(Some(&root));
    for _ in 0..3 {
        assert!(on.stop_checked(false).is_err());
        assert!(!on.enabled());
    }
    grown.fs.confirm_only_the_state_now_in(None);
    on.stop_checked(false).unwrap();
}

#[test]
fn quitting_after_a_recovery_lets_go_of_the_state() {
    let _quiet = ardia_telemetry::test_client::quiet_unless_counting();
    let grown = grown_past_the_limit();
    let on = stuck(&grown);
    on.turn_on(&path(&grown.folder)).unwrap();
    let open = || SyncStore::open(grown.data.path(), grown.fs.clone());
    assert!(matches!(open(), Err(OpenError::Busy)));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    assert!(on.shutdown_by(deadline).succeeded);
    assert!(open().is_ok_and(|store| store.initialized()));
}

#[test]
fn quitting_after_a_recovery_lets_go_of_the_state_even_while_a_round_is_stuck() {
    let _quiet = ardia_telemetry::test_client::quiet_unless_counting();
    let grown = grown_past_the_limit();
    let on = stuck(&grown);
    on.turn_on(&path(&grown.folder)).unwrap();
    let stuck_round = on.inner.lock();
    assert!(!on.shutdown_by(std::time::Instant::now()).finished);
    assert!(SyncStore::open(grown.data.path(), grown.fs.clone()).is_ok());
    drop(stuck_round);
}

#[test]
fn nobody_joins_a_recovery_before_its_setup_is_saved() {
    let _quiet = ardia_telemetry::test_client::quiet_unless_counting();
    let grown = grown_past_the_limit();
    let current = store_root(grown.data.path()).join("CURRENT");
    let before = std::fs::read(&current).unwrap();
    let on = stuck(&grown);
    let join = || crate::store::shared(grown.data.path(), grown.fs.clone());
    on.inner
        .lock()
        .writer
        .ready_for_setup(grown.data.path(), grown.fs.clone())
        .unwrap();
    assert!(matches!(join(), Err(OpenError::Busy)));
    let other = engine(grown.data.path(), grown.fs.clone());
    assert_eq!(other.status().state, SyncState::Stalled);
    assert_eq!(std::fs::read(&current).unwrap(), before);
    drop(other);
    on.inner.lock().writer.settle_past_oversized(false);
    assert!(matches!(join(), Err(OpenError::Oversized(_))));
    assert_eq!(std::fs::read(&current).unwrap(), before);

    on.turn_on(&path(&grown.folder)).unwrap();
    let in_use = on.store_in_use().unwrap();
    assert!(Arc::ptr_eq(&join().unwrap(), &in_use));
}

#[test]
fn recovered_sync_can_be_unlocked_again_without_a_relaunch() {
    let _quiet = ardia_telemetry::test_client::quiet_unless_counting();
    let grown = grown_past_the_limit();
    let on = stuck(&grown);
    on.turn_on(&path(&grown.folder)).unwrap();
    let device = on.doc.lock().device_id.clone().unwrap();
    assert!(on.unlock(&device));
    on.run_cycle_now(false, false);
    assert_eq!(on.status().state, SyncState::Updated);
}

#[test]
fn of_two_engines_past_the_same_state_only_the_first_replaces_it() {
    let _quiet = ardia_telemetry::test_client::quiet_unless_counting();
    let grown = grown_past_the_limit();
    let (first, second) = (stuck(&grown), stuck(&grown));
    let ready = |engine: &SyncEngine| {
        let mut inner = engine.inner.lock();
        inner
            .writer
            .ready_for_setup(grown.data.path(), grown.fs.clone())
            .map(drop)
    };
    ready(&first).unwrap();
    let refused = ready(&second).unwrap_err();
    assert!(refused.contains("another copy of Ardia"), "{refused}");
    assert!(second.turn_on(&path(&grown.folder)).is_err());
    let handle = first.inner.lock().writer.handle().cloned().unwrap();
    assert!(!handle.lock().closed());
    drop(handle);
    first.inner.lock().writer.settle_past_oversized(false);

    first.turn_on(&path(&grown.folder)).unwrap();
    assert!(second.turn_on(&path(&grown.folder)).is_err());
    drop(second);
    works_and_survives_a_relaunch(&grown, first, &path(&grown.folder));
}
