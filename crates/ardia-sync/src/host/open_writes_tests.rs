use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Weak};
use std::time::Duration;

use ardia_engine::SecretValue;
use ardia_state::actions::{Action, ActionError, Outcome};
use ardia_state::history::{History, HistoryEntry};
use ardia_state::sync_engine::IndexMap;
use ardia_state::{BrowserStore, ProfileId};
use parking_lot::Mutex;
use serde_json::{Value, json};

use crate::SyncEngine;
use crate::adapters::data_engine::fake;
use crate::adapters::{DeviceDetails, extensions};
use crate::host::{MainJob, MainThread, SyncHost};
use crate::keys::FileKeyStore;
use crate::store::RealFs;
use crate::tests::{fresh_store, pstr, tmp};
use crate::vault::PlainFolders;

struct SlowEngine {
    data: tempfile::TempDir,
    store: Arc<BrowserStore>,
    stuck: AtomicBool,
    starts: AtomicBool,
    calls: Mutex<Vec<String>>,
    extensions: Mutex<Option<Value>>,
    owed: Mutex<Vec<SyncSender<Option<Value>>>>,
    owed_secret: Mutex<Vec<SyncSender<Option<SecretValue>>>>,
}

impl SlowEngine {
    fn new(store: Arc<BrowserStore>) -> Arc<SlowEngine> {
        Arc::new(SlowEngine {
            data: tmp(),
            store,
            stuck: AtomicBool::new(false),
            starts: AtomicBool::new(true),
            calls: Mutex::default(),
            extensions: Mutex::default(),
            owed: Mutex::default(),
            owed_secret: Mutex::default(),
        })
    }

    fn as_main(self: &Arc<Self>) -> Weak<dyn MainThread> {
        let main: Arc<dyn MainThread> = self.clone();
        Arc::downgrade(&main)
    }

    fn called(&self, name: &str) -> usize {
        self.calls
            .lock()
            .iter()
            .filter(|call| *call == name)
            .count()
    }
}

impl MainThread for SlowEngine {
    fn is_shutting_down(&self) -> bool {
        false
    }
    fn on_main_thread(&self) -> bool {
        true
    }
    fn post(&self, job: MainJob) {
        job(self);
    }
    fn store(&self) -> &BrowserStore {
        &self.store
    }
    fn dispatch_action(&self, action: Action) -> Result<Outcome, ActionError> {
        self.store.dispatch(action)
    }
    fn profile_open(&self, _: &ProfileId) -> bool {
        true
    }
    fn history_ready(&self, _: &ProfileId) -> bool {
        true
    }
    fn bookmarks_read(&self, _: &str) -> bool {
        false
    }
    fn data_dir(&self) -> Option<std::path::PathBuf> {
        Some(self.data.path().into())
    }
    fn call(&self, _: &ProfileId, name: &str, _: Value, sender: SyncSender<Option<Value>>) -> bool {
        if !self.starts.load(Ordering::Acquire) {
            return false;
        }
        self.calls.lock().push(name.to_owned());
        let extensions = self.extensions.lock().clone();
        if extensions.is_some() && name == "ac_extensions_sync_state" {
            sender.send(extensions).unwrap();
        } else if self.stuck.load(Ordering::Acquire) {
            self.owed.lock().push(sender);
        } else {
            sender.send(Some(json!({ "ok": true }))).unwrap();
        }
        true
    }
    fn call_secret(
        &self,
        _: &ProfileId,
        name: &str,
        _: Value,
        sender: SyncSender<Option<SecretValue>>,
    ) -> bool {
        self.calls.lock().push(name.to_owned());
        self.owed_secret.lock().push(sender);
        true
    }
}

const KINDS: [&str; 3] = ["history", "passwords", "extensions"];

#[test]
fn a_write_without_an_answer_stays_open_until_the_engine_answers_or_drops_it() {
    let engine = SlowEngine::new(fresh_store("Slow"));
    let quitting = Arc::new(AtomicBool::new(false));
    let host = SyncHost::new(engine.store.clone(), Some(engine.as_main()), quitting);
    let (here, other) = (ProfileId::default_profile(), ProfileId::new("other"));
    let open = |profile: &ProfileId| KINDS.map(|kind| host.owed_a_write(profile, kind));
    let call = |name: &str| host.engine_call(&here, name, json!({}), Duration::ZERO);
    let secret = |name: &str| host.engine_call_secret(&here, name, json!({}), Duration::ZERO);

    assert!(call("ac_history_add").is_some());
    engine.starts.store(false, Ordering::Release);
    assert!(call("ac_history_add").is_none());
    engine.starts.store(true, Ordering::Release);
    engine.stuck.store(true, Ordering::Release);
    assert!(call("ac_extensions_sync_state").is_none());
    assert!(secret("ac_passwords_logins").is_none());
    assert_eq!(
        open(&here),
        [false; 3],
        "answered, never started, or a read"
    );
    engine.owed.lock().clear();
    engine.owed_secret.lock().clear();
    engine.calls.lock().clear();

    for name in ["ac_history_delete_urls", "ac_history_add"] {
        assert!(call(name).is_none());
    }
    assert!(call("ac_extensions_sync_apply").is_none());
    for name in ["ac_passwords_replace", "ac_passwords_remove_synced"] {
        assert!(secret(name).is_none());
    }
    assert_eq!(open(&here), [true; 3]);
    assert_eq!(open(&other), [false; 3]);
    let sent = [
        "ac_history_delete_urls",
        "ac_extensions_sync_apply",
        "ac_passwords_replace",
    ];
    assert_eq!(*engine.calls.lock(), sent, "the second write of a kind");
    assert!(call("ac_extensions_sync_state").is_none());
    assert_eq!(engine.called("ac_extensions_sync_state"), 1, "a read");
    engine.owed.lock().pop();
    let elsewhere = host.engine_call(&other, "ac_history_add", json!({}), Duration::ZERO);
    assert!(elsewhere.is_none());
    assert_eq!(engine.called("ac_history_add"), 1, "another profile");
    assert_eq!(open(&other), [true, false, false]);

    engine.owed.lock().remove(0).send(None).unwrap();
    assert_eq!(open(&here), [false, true, true], "a failure is an answer");
    assert!(call("ac_history_add").is_none());
    assert_eq!(engine.called("ac_history_add"), 2, "after the answer");
    engine.owed.lock().clear();
    assert_eq!(open(&here), [false, true, false], "the engine dropped it");
    engine.owed_secret.lock().clear();
    assert_eq!(open(&here), [false; 3]);
}

fn with_history(store: &BrowserStore, entries: Vec<HistoryEntry>) {
    let mut next = (*store.snapshot()).clone();
    let engine = next.engine_profile(&ProfileId::default_profile());
    Arc::make_mut(&mut next.history).insert(engine, Arc::new(History::from_entries(entries)));
    store.replace(next);
}

fn visited(at: i64) -> HistoryEntry {
    HistoryEntry {
        url: "https://example.com/page".into(),
        title: "Page".into(),
        favicon: None,
        visits: 1,
        last_visit: at,
        visit_times: vec![at],
        earlier_visit: None,
    }
}

fn synced(data: &tempfile::TempDir, name: &str) -> (Arc<SlowEngine>, Arc<SyncEngine>) {
    let store = fresh_store(name);
    with_history(&store, Vec::new());
    let slow = SlowEngine::new(store.clone());
    let sync = SyncEngine::with_fs(
        data.path(),
        true,
        store,
        Some(slow.as_main()),
        Box::new(FileKeyStore::new(data.path())),
        Arc::new(PlainFolders),
        name.to_owned(),
        DeviceDetails::default(),
        Arc::new(RealFs),
    );
    sync.prepare();
    for kind in [
        "settings",
        "pinned",
        "bookmarks",
        "tabs",
        "passwords",
        "extensions",
    ] {
        sync.doc.lock().types.insert(kind.into(), false);
    }
    sync.doc.lock().types.insert("history".into(), true);
    (slow, sync)
}

#[test]
fn history_waits_while_an_earlier_write_has_no_answer() {
    let (folder, a_data, b_data) = (tmp(), tmp(), tmp());
    let path = pstr(folder.path());
    let (a_engine, a) = synced(&a_data, "Sender");
    let (b_engine, b) = synced(&b_data, "Receiver");
    a.turn_on(&path).unwrap();
    a.run_cycle_now(false, false);
    b.enter_phrase(&path, &a.recovery_words().unwrap().join(" "))
        .unwrap();
    for _ in 0..2 {
        b.run_cycle_now(false, false);
        a.run_cycle_now(false, false);
    }
    let default = ProfileId::default_profile();
    let last_visit = || {
        let state = b_engine.store.snapshot();
        let history = state.history_of(&default).unwrap();
        history.entries().map(|entry| entry.last_visit).max()
    };
    let refused = || {
        let inner = b.inner.lock();
        let applying = inner.scopes.values().flat_map(|scope| &scope.applying);
        applying.flatten().filter(|batch| batch.f.is_some()).count()
    };
    let start = ardia_state::store::now_ms() - 86_400_000;

    b_engine.stuck.store(true, Ordering::Release);
    let late = b
        .host()
        .engine_call(&default, "ac_history_add", json!({}), Duration::ZERO);
    assert!(late.is_none());
    b_engine.stuck.store(false, Ordering::Release);
    for round in 1..=3 {
        with_history(&a_engine.store, vec![visited(start + round * 600_000)]);
        a.run_cycle_now(false, false);
        b.run_cycle_now(false, false);
        assert_eq!(b_engine.called("ac_history_add"), 1, "round {round}");
        assert_eq!(last_visit(), None, "round {round}");
        assert_eq!(refused(), 0, "round {round}: waiting isn't a refusal");
    }

    let owed = b_engine.owed.lock().remove(0);
    owed.send(Some(json!({ "added": 1 }))).unwrap();
    b.run_cycle_now(false, false);
    assert_eq!(b_engine.called("ac_history_add"), 2);
    assert_eq!(last_visit(), Some(start + 3 * 600_000));
}

#[test]
fn missing_extensions_wait_for_an_earlier_write_and_are_installed_after_it() {
    let engine = SlowEngine::new(fresh_store("Slow"));
    let quitting = Arc::new(AtomicBool::new(false));
    let host = SyncHost::new(engine.store.clone(), Some(engine.as_main()), quitting);
    let (mut cx, _) = fake::context((*engine.store.snapshot()).clone(), "AAAA");
    cx.host = host;
    cx.memory = Arc::default();
    let default = ProfileId::default_profile();
    let state = json!({ "ready": true, "extensions": [], "pending": [] });
    engine.extensions.lock().replace(state);
    let missing = ["a", "b"].map(|letter| {
        let record = json!({ "on": true, "inc": false, "pin": false });
        (extensions::extension_key(&letter.repeat(32)), record)
    });
    let missing = IndexMap::from(missing);
    let applied = || engine.called("ac_extensions_sync_apply");

    engine.stuck.store(true, Ordering::Release);
    let name = "ac_extensions_sync_apply";
    let late = cx
        .host
        .engine_call(&default, name, json!({}), Duration::ZERO);
    assert!(late.is_none());
    engine.stuck.store(false, Ordering::Release);
    for _ in 0..2 {
        extensions::reconcile(&cx, &default, &missing);
        assert_eq!(applied(), 1, "the earlier write is still open");
    }
    engine.owed.lock().clear();
    extensions::reconcile(&cx, &default, &missing);
    assert_eq!(applied(), 3, "both are installed after the answer");
}

#[test]
fn every_engine_call_of_an_adapter_is_known_as_a_read_or_a_write() {
    const READS: [&str; 2] = ["ac_extensions_sync_state", "ac_passwords_logins"];
    let mut called = std::collections::BTreeSet::new();
    let mut waiting = 0;
    for source in [
        include_str!("../adapters/bookmarks.rs"),
        include_str!("../adapters/extensions.rs"),
        include_str!("../adapters/history.rs"),
        include_str!("../adapters/passwords.rs"),
    ] {
        let shipped = source.split("\nmod tests {").next().unwrap();
        let quoted = shipped.split('"').skip(1).step_by(2);
        called.extend(quoted.filter(|text| text.starts_with("ac_")));
        waiting += shipped.matches("data_engine::writes_wait(").count();
    }
    let known = super::WRITES.into_iter().chain(READS).collect();
    assert_eq!(called, known);
    assert_eq!(waiting, KINDS.len(), "every kind of write waits");
}
