use std::cell::RefCell;
use std::fs::File;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::Duration;

use serde_json::json;
use ui::UiHost;
use ui::sync_api::{SyncAction, SyncAnswer, SyncReply};

use super::{
    Broken, GIVE_UP, Invariant, Lab, LabOptions, Scenario, Step, assert_holds, expect_only,
    explore, release,
};

const KEY: [u8; 32] = [7; 32];

struct HeldKey {
    fifo: tempfile::TempDir,
    gate: PathBuf,
    opened: Option<Receiver<std::io::Result<File>>>,
}

impl HeldKey {
    fn new(dir: &Path) -> Self {
        let fifo = tempfile::tempdir().expect("the key's own folder");
        let held = fifo.path().join("key");
        let name = std::ffi::CString::new(held.as_os_str().as_encoded_bytes()).expect("a path");
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let gate = dir.join(".sync-key-gate");
        std::os::unix::fs::symlink(&held, &gate).expect("the gate points at the held key");
        std::os::unix::fs::symlink(&gate, dir.join("sync-key-dev"))
            .expect("the key points at its gate");
        let (tell, opened) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tell.send(File::options().write(true).open(held));
        });
        Self {
            fifo,
            gate,
            opened: Some(opened),
        }
    }

    fn once_read(mut self) -> WaitingReader {
        let reader = self
            .opened
            .as_ref()
            .unwrap()
            .recv_timeout(GIVE_UP)
            .expect("nothing read the sync key")
            .expect("the gate opens");
        self.opened = None;
        WaitingReader { key: self, reader }
    }

    fn let_go(&mut self) -> bool {
        let Some(opened) = self.opened.take() else {
            return true;
        };
        let read_end = File::options()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(self.fifo.path().join("key"));
        read_end.is_ok() && matches!(opened.recv_timeout(GIVE_UP), Ok(Ok(_)))
    }
}

impl Drop for HeldKey {
    fn drop(&mut self) {
        let released = self.let_go();
        assert!(
            released || std::thread::panicking(),
            "the sync key opener did not finish during cleanup"
        );
    }
}

struct WaitingReader {
    key: HeldKey,
    reader: File,
}

impl WaitingReader {
    fn hand_over(mut self) {
        let ready = self.key.gate.with_extension("ready");
        std::fs::write(&ready, KEY).expect("the key for later reads");
        std::fs::rename(&ready, &self.key.gate).expect("later reads skip the gate");
        self.reader.write_all(&KEY).expect("the waiting read");
    }
}

pub(super) fn saved_doc(dir: &Path) -> Option<serde_json::Value> {
    use crate::sync_engine::store::{RealFs, migrate};
    use std::os::unix::fs::FileTypeExt;
    let fifo =
        std::fs::symlink_metadata(dir.join("sync.json")).is_ok_and(|m| m.file_type().is_fifo());
    if fifo {
        return None;
    }
    let doc = migrate::current_doc(&RealFs, dir).ok()??;
    Some(doc.to_value())
}

fn building(lab: &Lab) -> bool {
    lab.app.bridge.lock().sync_init.building()
}

pub(super) struct SyncRun {
    history_off: RefCell<bool>,
    stopped: RefCell<bool>,
    replies: RefCell<Vec<(&'static str, SyncReply, Option<SyncAnswer>)>>,
    quit: RefCell<bool>,
}

pub(super) fn sync_cold_start(telemetry: bool) -> (Lab, SyncRun) {
    let key = std::rc::Rc::new(RefCell::new(None));
    let slot = key.clone();
    let lab = Lab::new(LabOptions {
        data_dir: true,
        telemetry,
        prepare_data: Some(Box::new(move |dir| {
            let doc = json!({"v": 1, "enabled": true, "folder": dir.join("not-mounted"), "deviceId": "dev",
                "profiles": {"default": {"syncId": "s1", "enabled": true}}});
            std::fs::write(dir.join("sync.json"), doc.to_string()).expect("sync doc");
            *slot.borrow_mut() = Some(HeldKey::new(dir));
        })),
    });
    let key = key.borrow_mut().take().expect("a held key");
    lab.app.sync_command(ui::host::SyncCommand::Refresh);
    lab.settle();
    assert!(building(&lab), "sync cold init is waiting on its key");
    let waiting = key.once_read();
    lab.add_worker("sync cold init", move |lab| {
        waiting.hand_over();
        lab.settle_until("sync cold init finishing", |lab| !building(lab));
    });
    (
        lab,
        SyncRun {
            history_off: RefCell::new(false),
            stopped: RefCell::new(false),
            replies: RefCell::new(Vec::new()),
            quit: RefCell::new(false),
        },
    )
}

fn still_waiting(run: &SyncRun) -> bool {
    let mut waiting = false;
    for (_, reply, answer) in run.replies.borrow_mut().iter_mut() {
        if answer.is_none() {
            match reply.try_recv() {
                Ok(Some(got)) => *answer = Some(got),
                Ok(None) => waiting = true,
                Err(_) => {}
            }
        }
    }
    waiting
}

fn sync_check(lab: &Lab, run: &SyncRun, at_end: bool) -> Vec<Broken> {
    let waiting = still_waiting(run);
    let mut broken = Vec::new();
    if !at_end {
        return broken;
    }
    if waiting {
        lab.settles(|_| !still_waiting(run));
    }
    for (name, _, answer) in run.replies.borrow().iter() {
        if answer.is_none() {
            broken.push(Broken::new(
                Invariant::EveryRequestSettled,
                format!("{name} asked during cold init never got an answer"),
            ));
        }
    }
    let running = crate::sync_engine::ui_bridge::running(&lab.app);
    let saved = lab._data.as_ref().and_then(|dir| saved_doc(dir.path()));
    if *run.history_off.borrow() {
        let kept = match &running {
            Some(_) if !*run.quit.borrow() => {
                lab.app.sync_status().data_types.get("history") == Some(&false)
            }
            _ => saved
                .as_ref()
                .is_some_and(|doc| doc["types"]["history"] == json!(false)),
        };
        if !kept {
            broken.push(Broken::new(
                Invariant::UserSettingKept,
                format!(
                    "History sync was turned off during cold init but is {:?} (running: {}, saved types: {})",
                    lab.app.sync_status().data_types.get("history"),
                    running.is_some(),
                    saved.as_ref().map(|d| d["types"].to_string()).unwrap_or_default()
                ),
            ));
        }
    }
    if *run.stopped.borrow() {
        let on = running
            .as_ref()
            .is_some_and(|_| !*run.quit.borrow() && lab.app.sync_status().enabled)
            || saved
                .as_ref()
                .is_some_and(|doc| doc["enabled"] == json!(true));
        if on {
            broken.push(Broken::new(
                Invariant::UserSettingKept,
                "sync was turned off during cold init but is on again",
            ));
        }
    }
    broken
}

fn ask(lab: &Lab, run: &SyncRun, name: &'static str, action: SyncAction) {
    let reply = lab.app.sync_action(action);
    run.replies.borrow_mut().push((name, reply, None));
}

fn sync_cold_init() -> Scenario<SyncRun> {
    Scenario {
        name: "sync_engine ui_bridge cold init",
        start: || sync_cold_start(false),
        injections: vec![
            ("turn History sync off", |lab, run| {
                *run.history_off.borrow_mut() = true;
                lab.app.sync_command(ui::host::SyncCommand::SetType {
                    data_type: "history".into(),
                    on: false,
                });
            }),
            ("click Sync Now", |lab, run| {
                ask(lab, run, "Sync Now", SyncAction::SyncNow)
            }),
            ("turn sync off", |lab, run| {
                *run.stopped.borrow_mut() = true;
                ask(lab, run, "Stop", SyncAction::Stop { delete_data: false });
            }),
            ("quit", |lab, run| {
                *run.quit.borrow_mut() = true;
                lab.quit_within(Duration::ZERO);
            }),
        ],
        max_injections: 2,
        cancels: false,
        check: sync_check,
    }
}

#[test]
fn class3_sync_cold_init() {
    let report = explore(&sync_cold_init());
    expect_only(&report, &[Invariant::UserSettingKept]);
}

#[test]
fn class3_stop_sync_during_cold_init_then_quit() {
    assert_holds(
        &sync_cold_init(),
        &[
            Step::Inject("turn sync off"),
            Step::Inject("quit"),
            release("sync cold init"),
        ],
        Invariant::UserSettingKept,
    );
}

#[test]
fn a_held_key_waits_for_its_reader_and_later_reads_never_wait() {
    use crate::sync_engine::keys::{FileKeyStore, KeyStore};
    let dir = tempfile::tempdir().expect("data dir");
    let key = HeldKey::new(dir.path());
    let keys = FileKeyStore::new(dir.path());
    let (send, first) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(keys.load("dev"));
    });
    let waiting = key.once_read();
    assert!(
        matches!(first.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)),
        "the first read waits for the key"
    );
    waiting.hand_over();
    let read = first
        .recv_timeout(GIVE_UP)
        .expect("the first sync key read did not finish after release")
        .expect("a key");
    assert_eq!(read.as_slice(), KEY);
    let keys = FileKeyStore::new(dir.path());
    let again = keys.load("dev").expect("the key again");
    assert_eq!(again.as_slice(), KEY);
    keys.delete("dev");
    assert!(keys.load("dev").is_none(), "a removed key stays removed");
}

#[test]
fn a_held_key_nobody_reads_ends_its_thread_even_after_the_data_folder_is_gone() {
    let dir = tempfile::tempdir().expect("data dir");
    let mut key = HeldKey::new(dir.path());
    drop(dir);
    assert!(key.let_go(), "the thread waiting for a reader ends");
    assert!(key.opened.is_none());
}

#[test]
fn class3_a_quit_out_of_time_saves_the_choice_while_sync_still_waits_on_its_key() {
    let (lab, _run) = sync_cold_start(false);
    lab.app.sync_command(ui::host::SyncCommand::SetType {
        data_type: "history".into(),
        on: false,
    });
    lab.settle();
    lab.quit_within(Duration::ZERO);
    assert!(building(&lab), "the quit left while sync still waits");
    let saved = lab._data.as_ref().and_then(|dir| saved_doc(dir.path()));
    assert_eq!(
        saved.expect("a saved doc")["types"]["history"],
        json!(false)
    );
    lab.drain();
    assert!(!building(&lab));
    assert!(crate::sync_engine::ui_bridge::running(&lab.app).is_none());
}
