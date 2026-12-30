use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;
use state::ids::IdGen;
use state::persistence::session::{LoadOptions, SessionData};
use state::sync_engine::clocks::Clocks;
use state::sync_engine::scope::{
    FileKind, FileMeta, Listing, ScopeOptions, ScopeState, SyncRecord, Transport, TransportError,
    compact,
};
use state::{BrowserState, BrowserStore};

use super::adapters::DeviceDetails;
use super::keys::FileKeyStore;
use super::store::durable::{read_capped, read_regular_capped};
use super::vault::PlainFolders;
use super::{Durable, RealFs, SETTING_EDITS_REFUSED, SyncEngine, choices};

pub(super) struct CappedReads {
    cap: AtomicU64,
    refuse_steps: std::sync::atomic::AtomicBool,
    confirmed: parking_lot::Mutex<Option<Vec<u8>>>,
}

impl CappedReads {
    pub(super) fn uncapped() -> Arc<CappedReads> {
        Arc::new(CappedReads {
            cap: AtomicU64::new(RealFs.read_cap()),
            refuse_steps: std::sync::atomic::AtomicBool::new(false),
            confirmed: Default::default(),
        })
    }

    pub(super) fn confirm_only_the_state_now_in(&self, root: Option<&Path>) {
        *self.confirmed.lock() = root.map(|root| std::fs::read(root.join("CURRENT")).unwrap());
    }

    pub(super) fn lower_to(&self, cap: u64) {
        self.cap.store(cap, Ordering::SeqCst);
    }
}

impl Durable for CappedReads {
    fn read(&self, path: &Path) -> std::io::Result<Option<Vec<u8>>> {
        read_capped(path, self.read_cap())
    }
    fn read_regular(&self, path: &Path) -> std::io::Result<Option<Vec<u8>>> {
        read_regular_capped(path, self.read_cap())
    }
    fn read_cap(&self) -> u64 {
        self.cap.load(Ordering::SeqCst)
    }
    fn read_up_to(&self, path: &Path, cap: u64) -> std::io::Result<Option<Vec<u8>>> {
        read_capped(path, cap.min(self.read_cap()))
    }
    fn list(&self, dir: &Path) -> std::io::Result<Vec<String>> {
        RealFs.list(dir)
    }
    fn exists(&self, path: &Path) -> bool {
        RealFs.exists(path)
    }
    fn create_dir(&self, path: &Path) -> std::io::Result<()> {
        RealFs.create_dir(path)
    }
    fn write_tmp(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        let step = path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with(".f"));
        if step && self.refuse_steps.load(Ordering::SeqCst) {
            return Err(std::io::Error::other("the disk refused this step"));
        }
        RealFs.write_tmp(path, bytes)
    }
    fn fsync(&self, path: &Path) -> std::io::Result<()> {
        RealFs.fsync(path)
    }
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        RealFs.rename(from, to)
    }
    fn fsync_dir(&self, dir: &Path) -> std::io::Result<()> {
        let current = std::fs::read(dir.join("CURRENT")).ok();
        let confirmed = self.confirmed.lock();
        if confirmed.is_some() && current.is_some() && *confirmed != current {
            return Err(std::io::ErrorKind::Unsupported.into());
        }
        RealFs.fsync_dir(dir)
    }
    fn remove(&self, path: &Path) -> std::io::Result<()> {
        RealFs.remove(path)
    }
    fn remove_dir_all(&self, path: &Path) -> std::io::Result<()> {
        RealFs.remove_dir_all(path)
    }
    fn lock(&self, path: &Path) -> std::io::Result<Box<dyn Send + Sync>> {
        RealFs.lock(path)
    }
    fn ubiquitous(&self, _: &Path) -> bool {
        false
    }
}

const SMALL_CAP: u64 = 64 * 1024;

pub(super) fn engine(data: &Path, fs: Arc<CappedReads>) -> Arc<SyncEngine> {
    let store = Arc::new(BrowserStore::in_memory(
        BrowserState::from_session(
            SessionData::fresh(LoadOptions::default()),
            1_795_000_000_000,
        ),
        IdGen::with_launch("capped"),
    ));
    let engine = SyncEngine::with_fs(
        data,
        true,
        store,
        None,
        Box::new(FileKeyStore::new(data)),
        Arc::new(PlainFolders),
        "Capped Mac".to_owned(),
        DeviceDetails::default(),
        fs,
    );
    engine.prepare();
    engine
}

fn set_up(
    cap: u64,
) -> (
    tempfile::TempDir,
    tempfile::TempDir,
    Arc<CappedReads>,
    Arc<SyncEngine>,
) {
    set_up_at(cap, None)
}

fn set_up_at(
    cap: u64,
    wall: Option<i64>,
) -> (
    tempfile::TempDir,
    tempfile::TempDir,
    Arc<CappedReads>,
    Arc<SyncEngine>,
) {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let fs = Arc::new(CappedReads {
        cap: AtomicU64::new(RealFs.read_cap()),
        refuse_steps: std::sync::atomic::AtomicBool::new(false),
        confirmed: Default::default(),
    });
    let on = engine(data.path(), fs.clone());
    wall.into_iter().for_each(|wall| runs_at(&on, wall));
    on.turn_on(&folder.path().to_string_lossy()).unwrap();
    on.run_cycle_now(false, false);
    fs.lower_to(cap);
    (data, folder, fs, on)
}

fn bulky_scope(records: usize) -> ScopeState {
    let mut state = ScopeState::default();
    for n in 0..records {
        let value: String = (0..512)
            .map(|i| char::from(b'a' + ((i * 7 + n * 13) % 26) as u8))
            .collect();
        state.records.insert(
            format!("pin:bulk{n}"),
            SyncRecord {
                h: format!("0001790000000000-{n:04}-DEV1"),
                v: Value::String(value),
                o: ("DEV1".into(), 1),
            },
        );
    }
    state
}

pub(super) fn pend_a_bulk_scope_change(engine: &SyncEngine) {
    engine
        .inner
        .lock()
        .scopes
        .insert("bulk".to_owned(), bulky_scope(400));
}

fn history_synced(engine: &SyncEngine) -> bool {
    engine
        .doc
        .lock()
        .types
        .get("history")
        .copied()
        .unwrap_or(true)
}

fn refused_counted() -> u64 {
    telemetry::counts::take(telemetry::consent_now().as_ref())
        .get(SETTING_EDITS_REFUSED)
        .and_then(Value::as_u64)
        .unwrap_or(0)
}

#[test]
fn a_setting_beside_a_bulk_change_over_the_read_cap_survives_quit_and_relaunch() {
    let _quiet = telemetry::test_client::quiet_unless_counting();
    let (data, _folder, fs, on) = set_up(SMALL_CAP);
    pend_a_bulk_scope_change(&on);
    on.queue_type_synced("history", false);
    assert!(on.setting_edits_saved());
    assert!(!history_synced(&on));
    assert!(!on.published().types["history"]);
    let drained = on.shutdown_by(std::time::Instant::now() + std::time::Duration::from_secs(5));
    assert!(drained.finished, "{drained:?}");
    drop(on);
    let relaunched = engine(data.path(), fs);
    assert!(
        !history_synced(&relaunched),
        "the accepted setting was lost after quit"
    );
    assert!(!relaunched.published().types["history"]);
}

#[test]
fn a_setting_whose_own_step_is_refused_is_never_shown_as_applied() {
    let _started = telemetry::test_client::start_isolated(true);
    refused_counted();
    let (data, _folder, fs, on) = set_up(SMALL_CAP);
    fs.lower_to(64);
    on.queue_type_synced("history", false);
    assert!(on.setting_edits_saved());
    assert!(history_synced(&on), "a refused setting stayed applied");
    assert!(
        on.published().types["history"],
        "a refused setting was shown as applied"
    );
    assert_eq!(refused_counted(), 1);
    fs.lower_to(SMALL_CAP);
    on.queue_type_synced("history", false);
    assert!(on.setting_edits_saved());
    assert!(!history_synced(&on));
    assert!(!on.published().types["history"]);
    assert_eq!(refused_counted(), 0);
    drop(on);
    let relaunched = engine(data.path(), fs);
    assert!(!history_synced(&relaunched));
}

#[test]
fn a_setting_that_crashes_while_it_is_saved_never_holds_up_the_next_one_or_a_quit() {
    let _started = telemetry::test_client::start_isolated(true);
    refused_counted();
    let (data, _folder, fs, on) = set_up(SMALL_CAP);
    let synced = |engine: &SyncEngine, kind: &str| engine.doc.lock().types.get(kind).copied();
    on.hooks.lock().setting_staged = Some(Arc::new(|| panic!("told to crash")));
    let (answer, answered) = std::sync::mpsc::channel();
    let ack = choices::ChoiceAck::new(move |landed| answer.send(landed).unwrap());
    on.queue_type_synced_then("history", false, Some(ack));
    on.queue_type_synced("bookmarks", false);
    assert!(on.setting_edits_saved(), "the next setting still waits");
    assert!(
        !answered.try_recv().unwrap(),
        "a crashed setting isn't saved"
    );
    assert!(history_synced(&on));
    assert_eq!(synced(&on, "bookmarks"), Some(false));
    assert_eq!(refused_counted(), 1);
    let drained = on.shutdown_by(std::time::Instant::now() + std::time::Duration::from_secs(5));
    assert!(drained.finished, "{drained:?}");
    drop(on);
    let relaunched = engine(data.path(), fs);
    assert_eq!(synced(&relaunched, "bookmarks"), Some(false));
}

fn queue_a_setting_that_queues_a_refused_one(on: &Arc<SyncEngine>) {
    let me = Arc::clone(on);
    on.queue_setting_edit(
        |_| {},
        move |_, _| {
            me.queue_setting_edit(|_| {}, |_, _| false, None);
            true
        },
        None,
    );
    assert!(on.setting_edits_saved());
}

#[test]
fn a_setting_queued_while_another_is_saved_is_counted_where_the_first_one_is() {
    let _started = telemetry::test_client::start_isolated(true);
    refused_counted();
    let (_data, _folder, _fs, on) = set_up(SMALL_CAP);
    queue_a_setting_that_queues_a_refused_one(&on);
    assert_eq!(refused_counted(), 1);
    {
        let _nothing = telemetry::counts::counting_nothing();
        queue_a_setting_that_queues_a_refused_one(&on);
    }
    assert_eq!(refused_counted(), 0);
}

#[test]
fn a_crash_while_showing_the_settings_never_holds_up_the_next_one() {
    let _quiet = telemetry::test_client::quiet_unless_counting();
    let (_data, _folder, _fs, on) = set_up(SMALL_CAP);
    on.queue_setting_edit(
        |_| {},
        |engine, _| {
            engine.hooks.lock().publication_built = Some(Arc::new(|| panic!("told to crash")));
            true
        },
        None,
    );
    assert!(on.setting_edits_saved());
    assert!(on.hooks.lock().publication_built.is_none(), "it crashed");
    on.queue_type_synced("bookmarks", false);
    assert!(on.setting_edits_saved(), "the next setting still waits");
    assert!(!on.published().types["bookmarks"]);
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ends {
    Saved,
    Refused,
    Crashed,
    ShowingCrashed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum NextComes {
    WhileSaving,
    WhileShowing,
    Afterwards,
}

type Steps = Arc<[(Ends, NextComes)]>;
type Answers = Arc<parking_lot::Mutex<Vec<(usize, bool)>>>;

fn every_order(most: usize, arrivals: &[NextComes]) -> Vec<Steps> {
    let ends = [
        Ends::Saved,
        Ends::Refused,
        Ends::Crashed,
        Ends::ShowingCrashed,
    ];
    let longer = |before: &[Vec<(Ends, NextComes)>], arrivals: &[NextComes]| {
        let mut orders = Vec::new();
        for order in before {
            for end in ends {
                for next in arrivals {
                    orders.push([order.as_slice(), &[(end, *next)]].concat());
                }
            }
        }
        orders
    };
    let mut before = vec![Vec::new()];
    let mut all = Vec::new();
    for _ in 0..most {
        all.extend(longer(&before, &[NextComes::Afterwards]));
        before = longer(&before, arrivals);
    }
    all.into_iter().map(Arc::from).collect()
}

fn queue_step(on: &Arc<SyncEngine>, steps: &Steps, at: usize, answers: &Answers) {
    let Some(&(ends, next)) = steps.get(at) else {
        return;
    };
    let _quiet = telemetry::test_client::quiet_unless_counting();
    let answered = Arc::clone(answers);
    let ack = choices::ChoiceAck::new(move |landed| answered.lock().push((at, landed)));
    let (me, later, kept) = (Arc::clone(on), Arc::clone(steps), Arc::clone(answers));
    let queue_next = move || queue_step(&me, &later, at + 1, &kept);
    let crash = || std::panic::resume_unwind(Box::new("told to crash"));
    on.queue_setting_edit(
        |_| {},
        move |engine, ack| {
            if next == NextComes::WhileSaving {
                queue_next();
            }
            engine.hooks.lock().publication_built = Some(Arc::new(move || {
                if next == NextComes::WhileShowing {
                    queue_next();
                }
                if ends == Ends::ShowingCrashed {
                    crash();
                }
            }));
            if ends == Ends::Crashed {
                crash();
            }
            let landed = ends != Ends::Refused;
            ack.unwrap().answer(landed);
            landed
        },
        Some(ack),
    );
}

fn expected_answers(steps: &Steps) -> Vec<(usize, bool)> {
    let landed = |ends| matches!(ends, Ends::Saved | Ends::ShowingCrashed);
    steps
        .iter()
        .enumerate()
        .map(|(at, (ends, _))| (at, landed(*ends)))
        .collect()
}

#[test]
fn only_the_refused_step_queued_on_the_counting_thread_is_counted() {
    let _started = telemetry::test_client::start_isolated(true);
    let (_data, _folder, _fs, on) = set_up(SMALL_CAP);
    let orders = every_order(2, &[NextComes::WhileSaving, NextComes::WhileShowing]);
    for steps in orders {
        let answers = Answers::default();
        queue_step(&on, &steps, 0, &answers);
        assert!(on.setting_edits_saved(), "{steps:?}");
        assert_eq!(*answers.lock(), expected_answers(&steps), "{steps:?}");
        let refused = matches!(steps[0].0, Ends::Refused | Ends::Crashed);
        assert_eq!(refused_counted(), u64::from(refused), "{steps:?}");
    }
}

#[test]
fn every_order_of_three_settings_that_save_fail_or_crash_answers_each_once_in_turn() {
    let _quiet = telemetry::test_client::quiet_unless_counting();
    let (_data, _folder, _fs, on) = set_up(SMALL_CAP);
    let arrivals = [
        NextComes::WhileSaving,
        NextComes::WhileShowing,
        NextComes::Afterwards,
    ];
    let orders = every_order(3, &arrivals);
    assert_eq!(orders.len(), 4 + 12 * 4 + 12 * 12 * 4);
    for steps in orders {
        let answers = Answers::default();
        let mut at = 0;
        while at < steps.len() {
            queue_step(&on, &steps, at, &answers);
            assert!(on.setting_edits_saved(), "a setting waits: {steps:?}");
            let answered = answers.lock().len();
            assert!(answered > at, "no answer: {steps:?}");
            at = answered;
        }
        assert_eq!(*answers.lock(), expected_answers(&steps), "{steps:?}");
    }
}

#[test]
fn a_quit_ends_after_every_order_of_two_settings_that_save_fail_or_crash() {
    let _quiet = telemetry::test_client::quiet_unless_counting();
    let orders = every_order(2, &[NextComes::WhileSaving, NextComes::WhileShowing]);
    assert_eq!(orders.len(), 4 + 8 * 4);
    for steps in orders {
        let (_data, _folder, _fs, on) = set_up(SMALL_CAP);
        let answers = Answers::default();
        queue_step(&on, &steps, 0, &answers);
        let drained =
            on.shutdown_by(std::time::Instant::now() + std::time::Duration::from_secs(10));
        assert!(drained.finished, "{steps:?}: {drained:?}");
        assert_eq!(*answers.lock(), expected_answers(&steps), "{steps:?}");
    }
}

#[test]
fn a_background_save_while_a_setting_waits_never_carries_it_past_its_refusal() {
    let _quiet = telemetry::test_client::quiet_unless_counting();
    let (data, _folder, fs, on) = set_up(SMALL_CAP);
    let saver = Arc::downgrade(&on);
    let lowered = fs.clone();
    on.hooks.lock().setting_staged = Some(Arc::new(move || {
        if let Some(engine) = saver.upgrade() {
            assert!(engine.save_doc_now().is_ok());
        }
        lowered.lower_to(64);
    }));
    on.queue_type_synced("history", false);
    assert!(on.setting_edits_saved());
    assert!(history_synced(&on), "a refused setting stayed applied");
    fs.lower_to(SMALL_CAP);
    assert!(on.save_doc_now().is_ok());
    drop(on);
    let relaunched = engine(data.path(), fs);
    assert!(
        history_synced(&relaunched),
        "a background save wrote the refused setting"
    );
}

#[test]
fn a_setting_saved_while_the_old_sync_files_wait_writes_only_that_setting() {
    let _quiet = telemetry::test_client::quiet_unless_counting();
    let data = tempfile::tempdir().unwrap();
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/store/fixtures/with-device");
    for entry in std::fs::read_dir(&from).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), data.path().join(entry.file_name())).unwrap();
    }
    let fs = Arc::new(CappedReads {
        cap: AtomicU64::new(RealFs.read_cap()),
        refuse_steps: std::sync::atomic::AtomicBool::new(false),
        confirmed: Default::default(),
    });
    let waiting = engine(data.path(), fs);
    assert!(waiting.inner.lock().writer.deferred());
    waiting.doc.lock().folder = Some("/unsaved/elsewhere".into());
    let history_off: super::commits::DocOp = Arc::new(|doc: &mut state::sync::SyncDoc| {
        doc.types.insert("history".to_owned(), false);
        true
    });
    assert!(waiting.save_setting_alone(&history_off).is_ok());
    let saved = super::store::migrate::legacy_doc(&RealFs, data.path()).unwrap();
    assert_eq!(saved.types.get("history"), Some(&false));
    assert_ne!(
        saved.folder.as_deref(),
        Some("/unsaved/elsewhere"),
        "the setting's save carried an unrelated edit"
    );
    let live = waiting.doc.lock().clone();
    assert_eq!(live.types.get("history"), Some(&false));
    assert_eq!(live.folder.as_deref(), Some("/unsaved/elsewhere"));
}

#[test]
fn a_setting_already_in_the_working_doc_still_reaches_the_store() {
    let _quiet = telemetry::test_client::quiet_unless_counting();
    let (_data, _folder, _fs, on) = set_up(SMALL_CAP);
    pend_a_bulk_scope_change(&on);
    on.doc.lock().types.insert("history".to_owned(), false);
    on.queue_type_synced("history", false);
    assert!(on.setting_edits_saved());
    let saved = on
        .inner
        .lock()
        .writer
        .head()
        .and_then(|head| head.doc.types.get("history").copied());
    assert_eq!(
        saved,
        Some(false),
        "the setting was acknowledged without reaching the store"
    );
}

#[test]
fn a_profile_setting_for_a_link_that_is_gone_is_refused() {
    let _quiet = telemetry::test_client::quiet_unless_counting();
    let (_data, _folder, _fs, on) = set_up(SMALL_CAP);
    let (sent, answered) = std::sync::mpsc::channel();
    on.queue_profile_synced_then(
        &state::ProfileId::new("never-linked"),
        false,
        Some(super::choices::ChoiceAck::new(move |landed| {
            let _ = sent.send(landed);
        })),
    );
    assert!(on.setting_edits_saved());
    assert_eq!(answered.try_recv(), Ok(false));
}

#[test]
fn a_queued_setting_answers_only_once_its_step_lands_or_is_refused() {
    let _quiet = telemetry::test_client::quiet_unless_counting();
    let (_data, _folder, fs, on) = set_up(SMALL_CAP);
    let (sent, answered) = std::sync::mpsc::channel();
    let refused = sent.clone();
    fs.lower_to(64);
    on.queue_type_synced_then(
        "history",
        false,
        Some(super::choices::ChoiceAck::new(move |landed| {
            let _ = refused.send(landed);
        })),
    );
    assert!(on.setting_edits_saved());
    assert_eq!(answered.try_recv(), Ok(false));
    fs.lower_to(SMALL_CAP);
    on.queue_type_synced_then(
        "history",
        false,
        Some(super::choices::ChoiceAck::new(move |landed| {
            let _ = sent.send(landed);
        })),
    );
    assert!(on.setting_edits_saved());
    assert_eq!(answered.try_recv(), Ok(true));
    assert!(!history_synced(&on));
}

#[test]
fn an_acknowledgement_let_go_unanswered_answers_refused() {
    let (sent, answered) = std::sync::mpsc::channel();
    drop(super::choices::ChoiceAck::new(move |landed| {
        let _ = sent.send(landed);
    }));
    assert_eq!(answered.try_recv(), Ok(false));
}

fn swap_bulk_scope(engine: &SyncEngine, round: usize) {
    let mut inner = engine.inner.lock();
    inner.scopes.retain(|name, _| !name.starts_with("bulk"));
    inner
        .scopes
        .insert(format!("bulk{round}"), bulky_scope(40 + round));
}

fn saved_head(engine: &SyncEngine) -> super::store::Head {
    engine.inner.lock().writer.head().expect("a saved head")
}

#[test]
fn a_step_that_fails_after_its_compaction_keeps_the_unsaved_change_for_the_next_save() {
    let _quiet = telemetry::test_client::quiet_unless_counting();
    let (data, _folder, fs, on) = set_up(RealFs.read_cap());
    for round in 0..3 {
        swap_bulk_scope(&on, round);
        on.save();
    }
    let before = saved_head(&on).id;
    let generation_dir =
        super::store::store_root(data.path()).join(super::store::codec::gen_dir(before.generation));
    let chain: u64 = RealFs
        .list(&generation_dir)
        .unwrap()
        .iter()
        .map(|name| std::fs::metadata(generation_dir.join(name)).unwrap().len())
        .sum();
    fs.lower_to(chain);
    fs.refuse_steps.store(true, Ordering::SeqCst);
    swap_bulk_scope(&on, 3);
    on.save();
    let compacted = saved_head(&on);
    assert_eq!(
        compacted.id.generation,
        before.generation + 1,
        "compaction ran"
    );
    assert_eq!(compacted.id.n, 0, "the step itself was refused");
    assert!(!compacted.scopes.contains_key("bulk3"));
    fs.refuse_steps.store(false, Ordering::SeqCst);
    on.save();
    let landed = saved_head(&on);
    assert!(
        landed.scopes.contains_key("bulk3"),
        "the change the refused step carried was dropped"
    );
    assert!(!landed.scopes.contains_key("bulk2"));
    assert!(on.inner.lock().scopes.contains_key("bulk3"));
}

struct AnyFolder;

impl Transport for AnyFolder {
    fn write(&self, _: &str, _: &str) -> Result<String, TransportError> {
        Ok("written here".to_owned())
    }
    fn read(&self, _: &str, _: &[String]) -> Result<Listing, TransportError> {
        unreachable!()
    }
    fn remove(&self, _: &str, _: &[String]) -> Result<(), TransportError> {
        Ok(())
    }
}

fn due_for_a_snapshot_after_another_computer() -> ScopeState {
    let mut state = ScopeState::default();
    let file = |k: FileKind, s: Option<u64>| FileMeta {
        d: "A".to_owned(),
        vv: (k == FileKind::Snapshot).then(Default::default),
        k,
        s,
        at: 1_790_000_000_000,
        b: Some(100),
    };
    state.vv.extend([("A".to_owned(), 41), ("B".to_owned(), 1)]);
    let old = file(FileKind::Snapshot, None);
    state.files.insert("old snapshot".to_owned(), old);
    for s in 1..=41 {
        let log = file(FileKind::Log, Some(s));
        state.files.insert(format!("log {s}"), log);
    }
    state
}

#[test]
fn going_back_to_the_saved_state_keeps_a_computers_wait_for_its_turn() {
    let _quiet = telemetry::test_client::quiet_unless_counting();
    for reloads in [0, 1, 3] {
        let (_data, _folder, _fs, on) = set_up(RealFs.read_cap());
        let state = due_for_a_snapshot_after_another_computer();
        on.inner.lock().scopes.insert("turns".to_owned(), state);
        on.save();
        let writes = |through_sleep: fn() -> i64| {
            let mut options = ScopeOptions {
                through_sleep: &through_sleep,
                ..ScopeOptions::default()
            };
            let now = 1_790_010_000_000;
            let mut inner = on.inner.lock();
            let state = inner.scopes.get_mut("turns").unwrap();
            assert_eq!(state.files.len(), 42);
            compact(state, &AnyFolder, "turns", "B", now, &mut options, false).unwrap()
        };
        assert!(!writes(|| 0), "it's the other computer's turn first");
        for _ in 0..reloads {
            on.reload_from_head();
        }
        assert!(!writes(|| 119_999));
        assert!(writes(|| 120_000), "{reloads} reloads");
    }
}

fn runs_at(on: &SyncEngine, wall: i64) {
    runs_on(on, Clocks { wall, passed: 0 });
}

fn runs_on(on: &SyncEngine, clocks: Clocks) {
    let inner = on.inner.lock();
    inner.writer.outside().run_on(Arc::new(move || clocks));
}

fn joined_at(on: &SyncEngine, now: i64) {
    use super::APP_SCOPE;
    runs_at(on, now);
    on.save();
    let mut inner = on.inner.lock();
    {
        let mut doc = on.doc.lock();
        doc.joining = true;
        doc.setup_at = Some(now);
    }
    let app = inner.scopes.get_mut(APP_SCOPE).unwrap();
    app.await_remote = Some(true);
    app.await_since = Some(now);
    let mut other = ScopeState::default();
    other.damaged.insert("file".to_owned(), now);
    inner.scopes.insert("waits".to_owned(), other);
    drop(inner);
    on.save();
}

#[test]
fn a_clock_jump_right_before_the_last_save_survives_a_relaunch() {
    use super::APP_SCOPE;
    const DAY: i64 = 86_400_000;
    let _quiet = telemetry::test_client::quiet_unless_counting();
    for jump in [-5 * DAY, 5 * DAY] {
        for quits in [false, true] {
            let (data, _folder, fs, on) = set_up(RealFs.read_cap());
            let now = state::store::now_ms() - 10 * DAY;
            joined_at(&on, now);
            runs_at(&on, now + jump);
            if quits {
                let limit = std::time::Instant::now() + super::QUIT_WAIT;
                on.stop_by(super::quit::Stop::Last, limit);
            } else {
                on.save();
            }
            drop(on);
            let relaunched = engine(data.path(), fs);
            let inner = relaunched.inner.lock();
            let moved = Some(now + jump);
            assert_eq!(relaunched.doc.lock().setup_at, moved, "{jump}, {quits}");
            assert_eq!(inner.scopes[APP_SCOPE].await_since, moved);
            assert_eq!(inner.scopes["waits"].damaged["file"], now + jump);
        }
    }
}

#[test]
fn a_round_ends_a_wait_once_a_day_has_passed_on_both_clocks() {
    use super::APP_SCOPE;
    const HOUR: i64 = 3_600_000;
    let _quiet = telemetry::test_client::quiet_unless_counting();
    for (hours, waits) in [(23, true), (25, false)] {
        let (_data, _folder, _fs, on) = set_up(RealFs.read_cap());
        let now = state::store::now_ms() - 240 * HOUR;
        joined_at(&on, now);
        on.doc.lock().setup_at = None;
        let passed = hours * HOUR;
        let wall = now + passed;
        runs_on(&on, Clocks { wall, passed });
        on.run_cycle_now(false, false);
        let await_remote = on.inner.lock().scopes[APP_SCOPE].await_remote;
        assert_eq!(await_remote == Some(true), waits, "{hours}");
    }
}

#[test]
fn a_clock_jump_right_after_launch_survives_the_next_relaunch() {
    const DAY: i64 = 86_400_000;
    let _quiet = telemetry::test_client::quiet_unless_counting();
    for jump in [-5 * DAY, 5 * DAY] {
        let (data, _folder, fs, on) = set_up(RealFs.read_cap());
        let now = state::store::now_ms() - 10 * DAY;
        joined_at(&on, now);
        drop(on);
        let launched = engine(data.path(), fs.clone());
        let Clocks { wall, passed } = Clocks::read();
        let wall = wall + jump;
        runs_on(&launched, Clocks { wall, passed });
        launched.save();
        drop(launched);
        let relaunched = engine(data.path(), fs);
        let setup = relaunched.doc.lock().setup_at.unwrap();
        assert!((setup - now - jump).abs() < 30_000, "{jump}: {setup}");
        let since = relaunched.inner.lock().scopes["waits"].damaged["file"];
        assert!((since - now - jump).abs() < 30_000, "{jump}: {since}");
    }
}

#[test]
fn a_setting_saved_alone_takes_a_clock_jump_along_and_nothing_else() {
    const DAY: i64 = 86_400_000;
    let _quiet = telemetry::test_client::quiet_unless_counting();
    for jump in [-5 * DAY, 5 * DAY] {
        for goes_back in [false, true] {
            let case = format!("{jump}, {goes_back}");
            let (data, _folder, fs, on) = set_up(SMALL_CAP);
            let now = state::store::now_ms() - 10 * DAY;
            joined_at(&on, now);
            pend_a_bulk_scope_change(&on);
            let since = |engine: &SyncEngine, file: &str| {
                let inner = engine.inner.lock();
                inner.scopes["waits"].damaged.get(file).copied()
            };
            let mut inner = on.inner.lock();
            inner.scopes["waits"].damaged.insert("new".to_owned(), now);
            drop(inner);
            runs_at(&on, now + jump);
            on.queue_type_synced("history", false);
            assert!(on.setting_edits_saved());
            assert!(!history_synced(&on), "{case}");
            assert_eq!(since(&on, "new"), Some(now + jump), "{case}");
            if goes_back {
                on.reload_from_head();
                assert_eq!(since(&on, "file"), Some(now + jump), "{case}: moved once");
            }
            drop(on);
            let relaunched = engine(data.path(), fs);
            assert!(!history_synced(&relaunched), "{case}");
            let setup = relaunched.doc.lock().setup_at;
            assert_eq!(setup, Some(now + jump), "{case}");
            assert_eq!(since(&relaunched, "file"), Some(now + jump), "{case}");
            assert_eq!(since(&relaunched, "new"), None, "{case}: it was pending");
            assert!(!relaunched.inner.lock().scopes.contains_key("bulk"));
        }
    }
}

#[test]
fn a_save_of_one_scope_takes_the_clock_jump_of_another_but_not_its_pending_changes() {
    use super::commits::{Live, Step};
    use super::{APP_SCOPE, Inner};
    const DAY: i64 = 86_400_000;
    let _quiet = telemetry::test_client::quiet_unless_counting();
    for jump in [-5 * DAY, 5 * DAY] {
        let (_data, _folder, _fs, on) = set_up(SMALL_CAP);
        let now = state::store::now_ms() - 10 * DAY;
        joined_at(&on, now);
        runs_at(&on, now + jump);
        let mut inner = on.inner.lock();
        let Inner {
            doc,
            scopes,
            writer,
            ..
        } = &mut *inner;
        let pending = (0..400).map(|n| format!("{n}{}", "x".repeat(512)));
        scopes["waits"].unapplied = pending.collect();
        let step = Step {
            deltas: vec![APP_SCOPE.to_owned()],
            ..Step::default()
        };
        writer.commit(doc, scopes, Live::None, step).unwrap();
        let head = writer.head().unwrap();
        assert_eq!(head.scopes["waits"].damaged["file"], now + jump, "{jump}");
        assert_eq!(head.scopes[APP_SCOPE].await_since, Some(now + jump));
        assert_eq!(head.doc.setup_at, Some(now + jump), "{jump}");
        assert!(head.scopes["waits"].unapplied.is_empty(), "still pending");
        assert_eq!(scopes["waits"].unapplied.len(), 400, "{jump}");
    }
}

#[test]
fn the_setup_time_moves_in_the_same_save_as_the_waits_of_its_scope() {
    use super::commits::{Live, Step};
    use super::{APP_SCOPE, Inner};
    const DAY: i64 = 86_400_000;
    let _quiet = telemetry::test_client::quiet_unless_counting();
    for jump in [-5 * DAY, 5 * DAY] {
        let (_data, _folder, _fs, on) = set_up(RealFs.read_cap());
        let now = state::store::now_ms() - 10 * DAY;
        joined_at(&on, now);
        runs_at(&on, now + jump);
        let mut inner = on.inner.lock();
        let Inner {
            doc,
            scopes,
            writer,
            ..
        } = &mut *inner;
        let mut app = scopes.shift_remove(APP_SCOPE).unwrap();
        app.follow_computer_clock(writer.outside().clocks());
        let step = Step {
            deltas: vec![APP_SCOPE.to_owned()],
            ..Step::default()
        };
        writer
            .commit(doc, scopes, Live::State(APP_SCOPE, &mut app), step)
            .unwrap();
        let head = writer.head().unwrap();
        assert_eq!(head.scopes[APP_SCOPE].await_since, Some(now + jump));
        assert_eq!(head.doc.setup_at, Some(now + jump), "{jump}");
        scopes.insert(APP_SCOPE.to_owned(), app);
    }
}

#[test]
fn a_clock_correction_survives_going_back_to_the_saved_state_and_a_relaunch() {
    const DAY: i64 = 86_400_000;
    let _quiet = telemetry::test_client::quiet_unless_counting();
    let now = state::store::now_ms();
    let (data, _folder, fs, on) = set_up_at(RealFs.read_cap(), Some(now));
    let began = |engine: &SyncEngine| engine.inner.lock().scopes["waits"].damaged["file"];
    let mut state = ScopeState::default();
    state.damaged.insert("file".to_owned(), now);
    on.inner.lock().scopes.insert("waits".to_owned(), state);
    on.doc.lock().setup_at = Some(now);
    on.save();
    for (round, saves) in [(1, false), (2, true), (3, false)] {
        let corrected = now + round * 5 * DAY;
        let follow = |at: i64| {
            runs_at(&on, at);
            let mut inner = on.inner.lock();
            inner.scopes["waits"].follow_computer_clock(Clocks {
                wall: at,
                passed: 0,
            });
            inner.scopes["waits"].take_clock_moves()
        };
        follow(corrected - 5 * DAY);
        let moved = follow(corrected);
        assert_eq!(moved, 5 * DAY);
        let setup = on.doc.lock().setup_at.unwrap() + moved;
        on.doc.lock().setup_at = Some(setup);
        if saves {
            on.save();
        }
        for _ in 0..3 {
            on.reload_from_head();
            assert_eq!(began(&on), corrected);
            assert_eq!(on.doc.lock().setup_at.unwrap(), corrected);
        }
    }
    on.save();
    drop(on);
    let relaunched = engine(data.path(), fs);
    assert_eq!(began(&relaunched), now + 15 * DAY);
    assert_eq!(relaunched.doc.lock().setup_at.unwrap(), now + 15 * DAY);
}

#[test]
fn a_setup_time_ahead_of_the_clock_is_saved_as_now_and_waits_a_day_after_a_relaunch() {
    use super::links::{app_scope_of, ready_to_pair};
    const HOUR: i64 = 3_600_000;
    let _quiet = telemetry::test_client::quiet_unless_counting();
    let now = state::store::now_ms();
    let (data, _folder, fs, on) = set_up_at(RealFs.read_cap(), Some(now));
    let at = |wall: i64| Clocks { wall, passed: 0 };
    {
        let mut doc = on.doc.lock();
        doc.joining = true;
        doc.setup_at = Some(now + 120 * HOUR);
    }
    on.save();
    app_scope_of(&mut on.doc.lock(), &mut super::Scopes::new(), at(now));
    on.save();
    drop(on);
    for (hours, over) in [(1, false), (23, false), (25, true)] {
        let relaunched = engine(data.path(), fs.clone());
        let mut doc = relaunched.doc.lock().clone();
        assert_eq!((doc.joining, doc.setup_at), (true, Some(now)), "{hours}");
        let mut scopes = super::Scopes::new();
        let clocks = at(now + hours * HOUR);
        app_scope_of(&mut doc, &mut scopes, clocks);
        let ready = ready_to_pair(&doc, &scopes[super::APP_SCOPE], clocks);
        assert_eq!(ready, over, "{hours}");
    }
}
