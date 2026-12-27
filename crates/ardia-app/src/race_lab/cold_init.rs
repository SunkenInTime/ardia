use std::cell::RefCell;
use std::path::Path;
use std::time::{Duration, Instant};

use ardia_ui::UiHost;
use ardia_ui::sync_api::{SyncAction, SyncAnswer, SyncReply};
use serde_json::json;

use super::{
    Broken, Invariant, Lab, LabOptions, Scenario, Step, assert_holds, expect_only, explore, release,
};

fn serve_every_reader(fifo: &Path, text: &[u8]) {
    use std::io::Write;
    use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let still_fifo = std::fs::symlink_metadata(fifo).is_ok_and(|m| m.file_type().is_fifo());
        if !still_fifo {
            return;
        }
        let opened = std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(fifo);
        if let Ok(mut reader_end) = opened
            && reader_end.metadata().is_ok_and(|m| m.file_type().is_fifo())
        {
            let _ = reader_end.write_all(text);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn held_key(dir: &Path) -> std::sync::mpsc::Sender<()> {
    let gate = dir.join(".sync-key-gate");
    let made = std::process::Command::new("mkfifo")
        .arg(&gate)
        .status()
        .expect("mkfifo runs");
    assert!(made.success());
    std::os::unix::fs::symlink(&gate, dir.join("sync-key-dev"))
        .expect("the key points at its gate");
    let (release, released) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        let _ = released.recv_timeout(Duration::from_secs(60));
        serve_every_reader(&gate, &[7u8; 32]);
    });
    release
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
            *slot.borrow_mut() = Some(held_key(dir));
        })),
    });
    let release_key = key.borrow_mut().take().expect("a held key");
    lab.app.sync_command(ardia_ui::host::SyncCommand::Refresh);
    lab.settle();
    assert!(building(&lab), "sync cold init is waiting on its key");
    lab.add_worker("sync cold init", move |lab| {
        let _ = release_key.send(());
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

fn sync_check(lab: &Lab, run: &SyncRun, at_end: bool) -> Vec<Broken> {
    for (_, reply, answer) in run.replies.borrow_mut().iter_mut() {
        if answer.is_none()
            && let Ok(Some(got)) = reply.try_recv()
        {
            *answer = Some(got);
        }
    }
    let mut broken = Vec::new();
    if !at_end {
        return broken;
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    while run.replies.borrow().iter().any(|(_, _, a)| a.is_none()) && Instant::now() < deadline {
        lab.settle();
        for (_, reply, answer) in run.replies.borrow_mut().iter_mut() {
            if answer.is_none()
                && let Ok(Some(got)) = reply.try_recv()
            {
                *answer = Some(got);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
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
                lab.app.sync_command(ardia_ui::host::SyncCommand::SetType {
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
                lab.quit();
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
