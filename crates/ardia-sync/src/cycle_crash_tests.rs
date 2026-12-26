use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ardia_state::sync_api::{FolderRecreateResult, SyncState};
use serde_json::json;
use tempfile::TempDir;

use super::rebase_tests::{default_profile, pin_urls, pinned_set};
use super::tests::{Mac, mac, open_engine, tmp};
use super::{APP_SCOPE, Claimed, RESEED_SCOPES, SyncEngine};

#[derive(Clone, Copy, Debug, PartialEq)]
enum CrashesWhile {
    Beginning,
    OpeningTheFolder,
    LookingAtTheBrowser,
    TheAppIsOut,
    AProfileIsOut,
    WritingAgain,
    Showing,
}

const PLACES: [CrashesWhile; 7] = [
    CrashesWhile::Beginning,
    CrashesWhile::OpeningTheFolder,
    CrashesWhile::LookingAtTheBrowser,
    CrashesWhile::TheAppIsOut,
    CrashesWhile::AProfileIsOut,
    CrashesWhile::WritingAgain,
    CrashesWhile::Showing,
];

#[derive(Clone, Copy, Debug)]
enum Then {
    Syncs,
    SavesASetting,
    CrashesAgain,
}

const STEPS: [Then; 3] = [Then::Syncs, Then::SavesASetting, Then::CrashesAgain];

type Records = BTreeMap<String, BTreeSet<String>>;

fn syncing() -> (TempDir, Mac) {
    let (folder, m) = (tmp(), mac("Only"));
    m.turn_on_dir(folder.path());
    pin_urls(
        &m.store,
        &m.engine,
        &default_profile(),
        &["https://kept.example/"],
    );
    m.cycles(2);
    assert_eq!(state(&m.engine), SyncState::Updated);
    (folder, m)
}

fn state(engine: &SyncEngine) -> SyncState {
    engine.published().status.state
}

fn saved_records(engine: &SyncEngine) -> Records {
    let head = engine
        .inner
        .lock()
        .writer
        .head()
        .expect("the state is open");
    let keys = |(name, scope): (&String, &super::ScopeState)| {
        (name.clone(), scope.records.keys().cloned().collect())
    };
    head.scopes.iter().map(keys).collect()
}

fn crash_once(engine: &SyncEngine, place: CrashesWhile) -> Arc<AtomicBool> {
    let crashed = Arc::new(AtomicBool::new(false));
    let told = Arc::clone(&crashed);
    let crash = move || {
        if !told.swap(true, Ordering::SeqCst) {
            resume_unwind(Box::new("told to crash"));
        }
    };
    let out = |engine: &SyncEngine, crash: Box<dyn Fn() + Send>, app: bool| {
        engine.inner.lock().scope_out = Some(Box::new(move |scope| {
            if (scope == APP_SCOPE) == app {
                crash();
            }
        }));
    };
    match place {
        CrashesWhile::Beginning => {
            engine.hooks.lock().cycle_began = Some(Arc::new(move |_| crash()));
        }
        CrashesWhile::OpeningTheFolder => {
            engine.hooks.lock().vault_taken = Some(Arc::new(crash));
        }
        CrashesWhile::LookingAtTheBrowser => {
            engine.hooks.lock().snapshot_taken = Some(Arc::new(crash));
        }
        CrashesWhile::Showing => {
            engine.hooks.lock().publication_built = Some(Arc::new(crash));
        }
        CrashesWhile::TheAppIsOut => out(engine, Box::new(crash), true),
        CrashesWhile::AProfileIsOut => out(engine, Box::new(crash), false),
        CrashesWhile::WritingAgain => {
            let owed = json!([APP_SCOPE]);
            engine.doc.lock().extra.insert(RESEED_SCOPES.into(), owed);
            out(engine, Box::new(crash), true);
        }
    }
    crashed
}

fn sync_that_crashes(m: &Mac, place: CrashesWhile, before: &Records) {
    let crashed = crash_once(&m.engine, place);
    m.cycles(1);
    assert!(crashed.load(Ordering::SeqCst), "{place:?} never came");
    assert!(!m.engine.schedule.lock().running, "{place:?}");
    assert_eq!(state(&m.engine), SyncState::Stalled, "{place:?}");
    assert_eq!(saved_records(&m.engine), *before, "{place:?}");
}

#[test]
fn a_sync_that_crashes_anywhere_keeps_its_saved_state_whatever_comes_next() {
    for place in PLACES {
        for first in STEPS {
            for second in STEPS {
                let ((_folder, m), at) = (syncing(), format!("{place:?}, {first:?}, {second:?}"));
                let before = saved_records(&m.engine);
                assert!(before.len() > 1, "an app scope and a profile's");
                sync_that_crashes(&m, place, &before);
                let mut bookmarks = true;
                for step in [first, second] {
                    match step {
                        Then::Syncs => {
                            m.cycles(1);
                            assert_eq!(state(&m.engine), SyncState::Updated, "{at}");
                        }
                        Then::SavesASetting => {
                            bookmarks = !bookmarks;
                            m.engine.queue_type_synced("bookmarks", bookmarks);
                            assert!(m.engine.setting_edits_saved(), "{at}");
                        }
                        Then::CrashesAgain => sync_that_crashes(&m, place, &before),
                    }
                    assert_eq!(saved_records(&m.engine), before, "{at}");
                }
                let quit = m
                    .engine
                    .shutdown_by(Instant::now() + Duration::from_secs(10));
                assert!(quit.finished && quit.succeeded, "{at}: {quit:?}");

                let again = open_engine(m.data.path(), m.store.clone(), "Only");
                assert_eq!(saved_records(&again), before, "{at}");
                let synced = again.doc.lock().types.get("bookmarks").copied();
                assert_eq!(synced.unwrap_or(true), bookmarks, "{at}");
                again.run_cycle_now(false, false);
                assert_eq!(state(&again), SyncState::Updated, "{at}");
                assert_eq!(pinned_set(&m.store, &default_profile()).len(), 1, "{at}");
                again.shutdown();
            }
        }
    }
}

#[test]
fn the_sync_thread_goes_on_after_a_crash_anywhere_and_a_quit_never_waits() {
    let soon = |done: &dyn Fn() -> bool, what: &str| {
        let limit = Instant::now() + Duration::from_secs(60);
        while !done() {
            assert!(Instant::now() < limit, "{what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    for place in PLACES {
        for syncs_again in [true, false] {
            let (_folder, m) = syncing();
            let before = saved_records(&m.engine);
            let crashed = crash_once(&m.engine, place);
            assert!(m.engine.sync_now());
            m.engine.start_loop();
            let ended = || crashed.load(Ordering::SeqCst) && !m.engine.schedule.lock().running;
            soon(&ended, &format!("{place:?}: the crashed sync never ends"));
            assert_eq!(state(&m.engine), SyncState::Stalled, "{place:?}");
            if syncs_again {
                assert!(m.engine.sync_now());
                let updated = || state(&m.engine) == SyncState::Updated;
                soon(&updated, &format!("{place:?}: no sync after the crash"));
            }
            let quit = m
                .engine
                .shutdown_by(Instant::now() + Duration::from_secs(10));
            assert!(quit.finished && quit.succeeded, "{place:?}: {quit:?}");
            let again = open_engine(m.data.path(), m.store.clone(), "Only");
            assert_eq!(saved_records(&again), before, "{place:?}");
            again.shutdown();
        }
    }
}

#[test]
fn turning_sync_off_works_when_its_last_sync_crashes() {
    for place in PLACES {
        let (_folder, m) = syncing();
        let crashed = crash_once(&m.engine, place);
        m.engine.stop_checked(false).unwrap();
        assert!(crashed.load(Ordering::SeqCst), "{place:?} never came");
        assert!(!m.engine.enabled(), "{place:?}");
        assert_eq!(state(&m.engine), SyncState::Off, "{place:?}");
        assert!(m.engine.shutdown(), "{place:?}");
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum StopCrashes {
    BeforeSaving,
    RightAfterSaving,
    WhileShowing,
}

#[derive(Clone, Copy, Debug)]
enum AfterStop {
    StopsAgain,
    Syncs,
    SavesASetting,
    TurnsOnAgain,
    Quits,
}

const STOP_CRASHES: [StopCrashes; 3] = [
    StopCrashes::BeforeSaving,
    StopCrashes::RightAfterSaving,
    StopCrashes::WhileShowing,
];

const AFTER_STOP: [AfterStop; 5] = [
    AfterStop::StopsAgain,
    AfterStop::Syncs,
    AfterStop::SavesASetting,
    AfterStop::TurnsOnAgain,
    AfterStop::Quits,
];

fn stop_that_crashes(m: &Mac, place: StopCrashes, delete_data: bool) -> bool {
    let crash = || resume_unwind(Box::new("told to crash"));
    {
        let mut hooks = m.engine.hooks.lock();
        match place {
            StopCrashes::BeforeSaving => hooks.retired = Some(Arc::new(crash)),
            StopCrashes::RightAfterSaving => hooks.stop_saved = Some(Arc::new(crash)),
            StopCrashes::WhileShowing => {
                let engine = Arc::downgrade(&m.engine);
                hooks.retired = Some(Arc::new(move || {
                    if let Some(engine) = engine.upgrade() {
                        engine.hooks.lock().publication_built = Some(Arc::new(crash));
                    }
                }));
            }
        }
    }
    let stopped = m.engine.stop_checked(delete_data);
    let hooks = m.engine.hooks.lock();
    assert!(
        hooks.retired.is_none() && hooks.stop_saved.is_none() && hooks.publication_built.is_none(),
        "{place:?} never came"
    );
    drop(hooks);
    assert!(!m.engine.stopping(), "{place:?}: the mark stays");
    let still_on = place == StopCrashes::BeforeSaving;
    assert_eq!(m.engine.enabled(), still_on, "{place:?}");
    assert_eq!(stopped.is_err(), still_on, "{place:?}: {stopped:?}");
    assert_eq!(m.engine.published().enabled, still_on, "{place:?}");
    let shown = [SyncState::Off, SyncState::Updated][usize::from(still_on)];
    assert_eq!(state(&m.engine), shown, "{place:?}");
    still_on
}

#[test]
fn turning_sync_off_that_crashes_follows_what_was_saved_whatever_comes_next() {
    for place in STOP_CRASHES {
        for delete_data in [false, true] {
            for next in AFTER_STOP {
                let at = format!("{place:?}, deletes: {delete_data}, {next:?}");
                let (folder, m) = syncing();
                let before = saved_records(&m.engine);
                let mut on = stop_that_crashes(&m, place, delete_data);
                if on {
                    assert_eq!(saved_records(&m.engine), before, "{at}");
                }
                match next {
                    AfterStop::StopsAgain => {
                        m.engine.stop_checked(delete_data).unwrap();
                        on = false;
                    }
                    AfterStop::Syncs => m.cycles(1),
                    AfterStop::SavesASetting => {
                        m.engine.queue_type_synced("bookmarks", false);
                        assert!(m.engine.setting_edits_saved(), "{at}");
                    }
                    AfterStop::TurnsOnAgain => {
                        if !on {
                            m.turn_on_dir(folder.path());
                            on = true;
                        }
                    }
                    AfterStop::Quits => {}
                }
                assert_eq!(m.engine.enabled(), on, "{at}");
                let shown = [SyncState::Off, SyncState::Updated][usize::from(on)];
                assert_eq!(state(&m.engine), shown, "{at}");
                let quit = m
                    .engine
                    .shutdown_by(Instant::now() + Duration::from_secs(10));
                assert!(quit.finished && quit.succeeded, "{at}: {quit:?}");

                let again = open_engine(m.data.path(), m.store.clone(), "Only");
                assert_eq!(again.enabled(), on, "{at}");
                again.run_cycle_now(false, false);
                assert_eq!(state(&again), shown, "{at}");
                assert_eq!(pinned_set(&m.store, &default_profile()).len(), 1, "{at}");
                again.shutdown();
            }
        }
    }
}

#[test]
fn creating_the_folder_again_isnt_busy_for_good_after_a_crash() {
    let (_folder, m) = syncing();
    let crashed = crash_once(&m.engine, CrashesWhile::OpeningTheFolder);
    assert!(catch_unwind(AssertUnwindSafe(|| m.engine.recreate_folder())).is_err());
    assert!(crashed.load(Ordering::SeqCst));
    assert!(!m.engine.schedule.lock().running, "every later sync waits");
    assert_eq!(m.engine.recreate_folder(), FolderRecreateResult::Existing);
    m.cycles(1);
    assert_eq!(state(&m.engine), SyncState::Updated);
}

#[test]
fn a_refused_claim_leaves_the_mark_of_the_one_that_runs() {
    let flag = AtomicBool::new(false);
    let running = Claimed::of(&flag);
    assert!(running.is_some());
    for _ in 0..2 {
        assert!(Claimed::of(&flag).is_none(), "one is still running");
    }
    drop(running);
    assert!(Claimed::of(&flag).is_some());
}

#[test]
fn nothing_is_saved_once_the_saved_state_couldnt_be_loaded_again() {
    let (_folder, m) = syncing();
    let before = saved_records(&m.engine);
    {
        let mut inner = m.engine.inner.lock();
        inner.scopes.clear();
        SyncEngine::save_nothing_more(&mut inner);
    }
    m.engine.save();
    m.cycles(1);
    assert_eq!(state(&m.engine), SyncState::Stalled);
    assert!(m.engine.inner.lock().scopes.is_empty(), "no sync ran");
    let quit = m
        .engine
        .shutdown_by(Instant::now() + Duration::from_secs(10));
    assert!(quit.finished && !quit.succeeded, "{quit:?}");
    let again = open_engine(m.data.path(), m.store.clone(), "Only");
    assert_eq!(saved_records(&again), before);
    again.shutdown();
}
