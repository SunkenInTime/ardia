use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Weak};
use std::thread::{self, ThreadId};
use std::time::Duration;

use engine::SecretValue;
use parking_lot::Mutex;
use serde_json::{Value, json};
use state::actions::{Action, ActionError, Outcome};
use state::settings::SettingsPatch;
use state::{BrowserStore, ProfileId};

use super::SyncEngine;
use super::adapters::DeviceDetails;
use super::host::{MainJob, MainThread};
use super::keys::FileKeyStore;
use super::store::RealFs;
use super::tests::{fresh_store, mac, pstr, tmp};
use super::vault::PlainFolders;

mod load_order_tests;

struct MainQueue {
    profile_open: bool,
    history_ready: AtomicBool,
    bookmarks_read: AtomicBool,
    store: Arc<BrowserStore>,
    thread: ThreadId,
    jobs: Mutex<mpsc::Sender<MainJob>>,
}

impl MainQueue {
    fn new(store: Arc<BrowserStore>, jobs: mpsc::Sender<MainJob>, profile_open: bool) -> Arc<Self> {
        Arc::new(Self {
            profile_open,
            history_ready: false.into(),
            bookmarks_read: true.into(),
            store,
            thread: thread::current().id(),
            jobs: Mutex::new(jobs),
        })
    }
}

pub(crate) fn current_thread(store: Arc<BrowserStore>) -> Arc<dyn MainThread> {
    MainQueue::new(store, mpsc::channel().0, false)
}

impl MainThread for MainQueue {
    fn is_shutting_down(&self) -> bool {
        false
    }

    fn on_main_thread(&self) -> bool {
        thread::current().id() == self.thread
    }

    fn post(&self, job: MainJob) {
        let _ = self.jobs.lock().send(job);
    }

    fn store(&self) -> &BrowserStore {
        &self.store
    }

    fn dispatch_action(&self, action: Action) -> Result<Outcome, ActionError> {
        self.store.dispatch(action)
    }

    fn profile_open(&self, _: &ProfileId) -> bool {
        self.profile_open
    }

    fn history_ready(&self, _: &ProfileId) -> bool {
        self.history_ready.load(Ordering::Relaxed)
    }

    fn bookmarks_read(&self, _: &str) -> bool {
        self.bookmarks_read.load(Ordering::Relaxed)
    }

    fn data_dir(&self) -> Option<std::path::PathBuf> {
        None
    }

    fn call(&self, _: &ProfileId, _: &str, _: Value, _: mpsc::SyncSender<Option<Value>>) -> bool {
        false
    }

    fn call_secret(
        &self,
        _: &ProfileId,
        _: &str,
        _: Value,
        _: mpsc::SyncSender<Option<SecretValue>>,
    ) -> bool {
        false
    }
}

#[test]
fn a_sync_setting_without_a_thread_never_waits_for_a_cycle_that_waits_for_main() {
    let folder = tmp();
    let path = pstr(folder.path());
    let sender = mac("Sender");
    sender.engine.turn_on(&path).unwrap();
    sender.cycles(1);

    let data = tmp();
    let store = fresh_store("Receiver");
    let (post, posted) = mpsc::channel();
    let main = MainQueue::new(store.clone(), post, false);
    let weak: Weak<dyn MainThread> = {
        let shared: Arc<dyn MainThread> = main.clone();
        Arc::downgrade(&shared)
    };
    let receiver = SyncEngine::with_fs(
        data.path(),
        true,
        store.clone(),
        Some(weak),
        Box::new(FileKeyStore::new(data.path())),
        Arc::new(PlainFolders),
        "Receiver".to_owned(),
        DeviceDetails::default(),
        Arc::new(RealFs),
    );
    receiver.prepare();
    let run_main_jobs = || {
        while let Ok(job) = posted.try_recv() {
            job(main.as_ref());
        }
    };
    receiver.enter_phrase(&path, &sender.words()).unwrap();
    for _ in 0..2 {
        receiver.run_cycle_now(false, false);
        run_main_jobs();
        sender.cycles(1);
    }
    sender
        .store
        .dispatch(Action::UpdateSettings {
            patch: SettingsPatch::new().set("searchEngine", "duckduckgo"),
            from_sync: false,
        })
        .unwrap();
    sender.cycles(1);
    let arrived = || store.snapshot().settings.get("searchEngine") == Some(json!("duckduckgo"));
    assert!(!arrived());

    let cycling = receiver.clone();
    let cycle = thread::spawn(move || cycling.run_cycle_now(false, false));
    let waiting = loop {
        let job = posted
            .recv_timeout(Duration::from_secs(60))
            .expect("the cycle asks the main thread for something");
        if receiver.inner.try_lock().is_none() {
            break job;
        }
        job(main.as_ref());
    };
    receiver.hooks.lock().settings_thread_refused = true;
    receiver.queue_type_synced("history", false);
    waiting(main.as_ref());
    let finish = |cycle: thread::JoinHandle<()>| {
        while !cycle.is_finished() {
            if let Ok(job) = posted.recv_timeout(Duration::from_millis(5)) {
                job(main.as_ref());
            }
        }
        cycle.join().unwrap();
    };
    finish(cycle);
    assert!(
        arrived(),
        "the cycle gave up on the main thread, which was waiting for the cycle"
    );
    assert_ne!(history_synced(&receiver), Some(false));
    let cycling = receiver.clone();
    finish(thread::spawn(move || cycling.run_cycle_now(false, false)));
    assert_eq!(
        history_synced(&receiver),
        Some(false),
        "the next cycle saves the setting"
    );
}

fn history_synced(engine: &SyncEngine) -> Option<bool> {
    engine.doc.lock().types.get("history").copied()
}

#[test]
fn a_sync_setting_without_a_thread_is_saved_by_the_sync_loop_as_it_ends() {
    let folder = tmp();
    let only = mac("Only");
    only.engine.turn_on(&pstr(folder.path())).unwrap();
    only.cycles(1);
    let (entered, inside) = mpsc::channel();
    let (report, stopped) = mpsc::channel();
    let schedule = only.engine.schedule.clone();
    let wake = only.engine.wake.clone();
    let limit = Duration::from_secs(60);
    let entered = Mutex::new(Some(entered));
    only.engine.hooks.lock().cycle_began = Some(Arc::new(move |_| {
        let Some(entered) = entered.lock().take() else {
            return;
        };
        let mut schedule = schedule.lock();
        entered.send(()).unwrap();
        let _ = wake.wait_while_for(&mut schedule, |schedule| !schedule.stop, limit);
        let _ = report.send(schedule.stop);
    }));
    assert!(only.engine.sync_now());
    only.engine.start_loop();
    inside.recv_timeout(limit).unwrap();
    assert!(only.engine.doc.try_lock().is_none());
    only.engine.hooks.lock().settings_thread_refused = true;
    only.engine.queue_type_synced("history", false);
    assert!(only.engine.shutdown_within(limit));
    assert_eq!(
        stopped.try_recv(),
        Ok(true),
        "the cycle must observe shutdown while it holds the document lock"
    );
    assert_eq!(history_synced(&only.engine), Some(false));
}

#[test]
fn a_quit_never_waits_past_its_deadline_for_a_sync_setting_without_a_thread() {
    for loop_runs in [false, true] {
        let folder = tmp();
        let only = mac("Only");
        only.engine.turn_on(&pstr(folder.path())).unwrap();
        only.cycles(1);
        only.engine.hooks.lock().settings_thread_refused = true;
        only.engine.queue_type_synced("history", false);
        let held = only.engine.inner.lock();
        if loop_runs {
            only.engine.start_loop();
        }
        let (ended, end) = mpsc::channel();
        let quitting = only.engine.clone();
        let quit = thread::spawn(move || {
            let _ = ended.send(quitting.shutdown_within(Duration::from_millis(200)));
        });
        let saved = end.recv_timeout(Duration::from_secs(20));
        drop(held);
        quit.join().unwrap();
        assert_eq!(
            saved,
            Ok(false),
            "the quit ends while the lock is held and says it isn't saved, loop: {loop_runs}"
        );
    }
}

#[test]
fn a_later_sync_setting_that_gets_a_thread_saves_the_one_before_it() {
    let folder = tmp();
    let only = mac("Only");
    only.engine.turn_on(&pstr(folder.path())).unwrap();
    only.cycles(1);
    only.engine.hooks.lock().settings_thread_refused = true;
    only.engine.queue_type_synced("history", false);
    only.engine.hooks.lock().settings_thread_refused = false;
    only.engine.queue_type_synced("bookmarks", false);
    assert!(only.engine.setting_edits_saved());
    let doc = only.engine.doc.lock();
    assert_eq!(doc.types.get("history"), Some(&false));
    assert_eq!(doc.types.get("bookmarks"), Some(&false));
}

#[test]
fn a_sync_setting_without_a_thread_is_saved_after_sync_is_turned_off() {
    let folder = tmp();
    let only = mac("Only");
    only.engine.turn_on(&pstr(folder.path())).unwrap();
    only.cycles(1);
    only.engine.hooks.lock().settings_thread_refused = true;
    let choosing = Arc::downgrade(&only.engine);
    only.engine.hooks.lock().retired = Some(Arc::new(move || {
        if let Some(engine) = choosing.upgrade() {
            engine.queue_type_synced("history", false);
        }
    }));
    only.engine.stop_checked(false).unwrap();
    assert!(
        only.engine.schedule.lock().due.is_some(),
        "the setting still has a cycle coming to save it"
    );
    only.engine.start_loop();
    assert!(only.engine.setting_edits_saved());
    assert_eq!(history_synced(&only.engine), Some(false));
}
