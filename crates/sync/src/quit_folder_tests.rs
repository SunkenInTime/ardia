use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use state::sync_api::SyncState;

use super::QUIT_WAIT;
use super::adapters::pinned::PIN_TAB;
use super::choices::ChoiceAck;
use super::rebase_tests::{default_profile, pin_urls, pinned_set};
use super::sync_folder::tests::files_in;
use super::sync_folder::{FOLDER_WAIT_AT_QUIT, TIME_TO_SAVE_AT_QUIT, latest_wait};
use super::tests::{Mac, mac, open_engine, tmp};

const GIVE_UP: Duration = Duration::from_secs(60);
const PATIENCE: Duration = Duration::from_millis(100);

struct Held {
    reached: Receiver<()>,
    release: Sender<()>,
    count: Arc<AtomicUsize>,
}

fn hold_access(m: &Mac, at: usize) -> Held {
    let (reach, reached) = channel();
    let (release, released) = channel::<()>();
    let (reach, released) = (Mutex::new(reach), Mutex::new(released));
    let count = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&count);
    let hook = move || {
        if counted.fetch_add(1, Ordering::SeqCst) == at {
            let _ = reach.lock().send(());
            let _ = released.lock().recv();
        }
    };
    *m.engine.folder_patience.before_access.lock() = Some(Arc::new(hook));
    Held {
        reached,
        release,
        count,
    }
}

fn wait_for(done: impl Fn() -> bool, what: &str) {
    let limit = Instant::now() + GIVE_UP;
    while !done() {
        assert!(Instant::now() < limit, "{what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn with_a_new_pin(folder: &Path) -> Mac {
    let m = mac("Quits");
    m.turn_on_dir(folder);
    let add = |url| pin_urls(&m.store, &m.engine, &default_profile(), &[url]);
    add("https://first.example/");
    m.cycles(2);
    add("https://second.example/");
    m
}

fn pins_that_reach_another_device(folder: &Path, words: &str) -> usize {
    let other = mac("Other");
    let path = folder.to_string_lossy();
    other.engine.enter_phrase(&path, words).unwrap();
    other.cycles(2);
    let pins = {
        let inner = other.engine.inner.lock();
        let records = inner.scopes.values().flat_map(|scope| &scope.records);
        records
            .filter(|(key, record)| key.starts_with(PIN_TAB) && !record.v.is_null())
            .count()
    };
    other.engine.shutdown();
    pins
}

#[test]
fn a_quit_leaves_any_stuck_folder_access_and_loses_nothing() {
    let accesses = {
        let folder = tmp();
        let m = with_a_new_pin(folder.path());
        let held = hold_access(&m, usize::MAX);
        m.cycles(1);
        assert_eq!(m.engine.published().status.state, SyncState::Updated);
        let arrived = pins_that_reach_another_device(folder.path(), &m.words());
        assert_eq!(arrived, 2, "without a stuck access");
        held.count.load(Ordering::SeqCst)
    };
    assert!(accesses >= 4, "status, reads and a write: {accesses}");
    for at in 0..accesses {
        for lands_late in [false, true] {
            let case = format!("access {at} of {accesses}, lands late: {lands_late}");
            let folder = tmp();
            let m = with_a_new_pin(folder.path());
            let words = m.words();
            let held = hold_access(&m, at);
            m.engine.folder_patience.wait_at_quit(PATIENCE);
            assert!(m.engine.sync_now());
            m.engine.start_loop();
            held.reached.recv_timeout(GIVE_UP).expect(&case);

            let landed = Arc::new(AtomicBool::new(false));
            let told = Arc::clone(&landed);
            let ack = ChoiceAck::new(move |saved| told.store(saved, Ordering::SeqCst));
            m.engine
                .queue_type_synced_then("bookmarks", false, Some(ack));
            let quit = m.engine.shutdown_by(Instant::now() + GIVE_UP);
            assert!(quit.finished && quit.succeeded, "{case}: {quit:?}");
            assert!(landed.load(Ordering::SeqCst), "{case}: the setting is lost");
            assert_eq!(
                m.engine.folder_patience.accesses.load(Ordering::SeqCst),
                1,
                "{case}: the quit waited for the stuck access"
            );

            let let_go = || {
                let kept = files_in(folder.path());
                held.release.send(()).unwrap();
                let accesses = &m.engine.folder_patience.accesses;
                wait_for(|| accesses.load(Ordering::SeqCst) == 0, &case);
                assert_eq!(
                    files_in(folder.path()),
                    kept,
                    "{case}: changed after the quit"
                );
            };
            if !lands_late {
                let_go();
            }
            let again = open_engine(m.data.path(), m.store.clone(), "Quits");
            assert_eq!(again.doc.lock().types.get("bookmarks"), Some(&false));
            again.run_cycle_now(false, false);
            again.run_cycle_now(false, false);
            assert_eq!(again.published().status.state, SyncState::Updated, "{case}");
            again.shutdown();
            assert_eq!(
                pins_that_reach_another_device(folder.path(), &words),
                2,
                "{case}: a pin never arrived"
            );
            if lands_late {
                let_go();
                let last = open_engine(m.data.path(), m.store.clone(), "Quits");
                last.run_cycle_now(false, false);
                assert_eq!(last.published().status.state, SyncState::Updated, "{case}");
                last.shutdown();
                let arrived = pins_that_reach_another_device(folder.path(), &words);
                assert_eq!(arrived, 2, "{case}");
                assert_eq!(pinned_set(&m.store, &default_profile()).len(), 2, "{case}");
            }
        }
    }
}

#[test]
fn a_quit_with_its_usual_time_saves_everything_while_the_folder_is_stuck() {
    let folder = tmp();
    let m = with_a_new_pin(folder.path());
    let held = hold_access(&m, 1);
    assert!(m.engine.sync_now());
    m.engine.start_loop();
    held.reached.recv_timeout(GIVE_UP).unwrap();
    m.engine.queue_type_synced("bookmarks", false);
    assert!(m.engine.shutdown(), "the quit ran out of its own time");
    assert_eq!(m.engine.folder_patience.accesses.load(Ordering::SeqCst), 1);
    held.release.send(()).unwrap();
    let again = open_engine(m.data.path(), m.store.clone(), "Quits");
    assert_eq!(again.doc.lock().types.get("bookmarks"), Some(&false));
    again.run_cycle_now(false, false);
    assert_eq!(again.published().status.state, SyncState::Updated);
}

#[test]
fn waiting_for_the_folder_always_leaves_a_quit_time_to_save() {
    let now = Instant::now();
    for millis in (0..=10_000).step_by(10) {
        let deadline = now + Duration::from_millis(millis);
        let saving = deadline - latest_wait(now, deadline);
        let wanted = TIME_TO_SAVE_AT_QUIT.min(Duration::from_millis(millis) / 2);
        assert_eq!(saving, wanted, "{millis} ms to quit");
    }
    let usual = latest_wait(now, now + QUIT_WAIT);
    assert_eq!(now + QUIT_WAIT - usual, TIME_TO_SAVE_AT_QUIT);
    assert_eq!(latest_wait(now + QUIT_WAIT, now), now + QUIT_WAIT);
}

#[test]
fn a_slow_folder_is_waited_for_until_a_quit_has_waited_long_enough() {
    let folder = tmp();
    let m = with_a_new_pin(folder.path());
    let held = hold_access(&m, 1);
    m.engine.folder_patience.wait_at_quit(GIVE_UP);
    assert!(m.engine.sync_now());
    m.engine.start_loop();
    held.reached.recv_timeout(GIVE_UP).unwrap();
    let quitting = Arc::clone(&m.engine);
    let quit = std::thread::spawn(move || quitting.shutdown_by(Instant::now() + GIVE_UP));
    wait_for(|| m.engine.schedule.lock().stop, "the quit never began");
    held.release.send(()).unwrap();
    let quit = quit.join().unwrap();
    assert!(quit.finished && quit.succeeded, "{quit:?}");
    assert!(held.count.load(Ordering::SeqCst) > 2, "the sync went on");
    assert!(FOLDER_WAIT_AT_QUIT <= Duration::from_secs(3));
}

#[test]
fn turning_sync_off_at_a_quit_leaves_a_stuck_folder_access_too() {
    let folder = tmp();
    let m = with_a_new_pin(folder.path());
    let held = hold_access(&m, 1);
    m.engine.folder_patience.wait_at_quit(PATIENCE);
    let stopping = Arc::clone(&m.engine);
    let stop = std::thread::spawn(move || stopping.stop_checked(false));
    held.reached.recv_timeout(GIVE_UP).unwrap();
    let quit = m.engine.shutdown_by(Instant::now() + GIVE_UP);
    assert!(quit.finished && quit.succeeded, "{quit:?}");
    stop.join().unwrap().unwrap();
    held.release.send(()).unwrap();
    let again = open_engine(m.data.path(), m.store.clone(), "Quits");
    assert!(!again.enabled());
}
