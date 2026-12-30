use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use app::sync_engine::ui_bridge;
use app::{AppCoordinator, CoordinatorConfig};
use engine::{BrowserEngine, MockBrowserEngine};
use serde_json::json;
use state::settled::Settled;
use ui::UiHost;
use ui::sync_api::{SyncAction, SyncAnswer};

use super::held_file::{HeldFile, background};
use crate::common::{GIVE_UP, fresh_store, pump_until};

pub(super) fn held_sync_doc(dir: &Path) -> HeldFile {
    let doc = json!({"v": 1, "enabled": false, "deviceId": "dev"});
    HeldFile::new(dir, "sync.json", doc.to_string())
}

fn enabled_with_held_key(dir: &Path) -> HeldFile {
    let doc = json!({"v": 1, "enabled": true, "folder": dir.join("not-mounted"), "deviceId": "dev",
           "profiles": {"default": {"syncId": "s1", "enabled": true}}});
    std::fs::write(dir.join("sync.json"), doc.to_string()).unwrap();
    HeldFile::new(dir, "sync-key-dev", [7u8; 32])
}

pub(super) fn wait_for_the_cold_start_to_read(app: &AppCoordinator, held: &HeldFile) {
    assert!(ui_bridge::engine(app).is_none());
    held.wait_for_readers(1);
}

fn cold_start_pumped_while_held(dir: &Path, held: &HeldFile) -> Arc<AppCoordinator> {
    let app = coordinator(dir);
    wait_for_the_cold_start_to_read(&app, held);
    refresh_and_pump(&app);
    app
}

fn refresh_and_pump(app: &AppCoordinator) {
    for _ in 0..5 {
        app.sync_command(ui::host::SyncCommand::Refresh);
        app.pump();
    }
}

fn drained_within(app: &AppCoordinator, within: Duration) -> Settled {
    ui_bridge::shutdown_by(app, Instant::now() + within)
}

pub(super) fn coordinator(dir: &Path) -> Arc<AppCoordinator> {
    let store = Arc::new(fresh_store("syncinit"));
    let engine: Arc<dyn BrowserEngine> = Arc::new(MockBrowserEngine::started());
    let app = AppCoordinator::new(
        store,
        engine,
        CoordinatorConfig {
            data_dir: Some(dir.to_path_buf()),
            scratch: true,
            ..CoordinatorConfig::default()
        },
    );
    app.start();
    app.pump();
    app
}

#[test]
fn a_cold_sync_start_never_reads_the_sync_document_on_the_pumping_thread() {
    let dir = tempfile::tempdir().unwrap();
    let doc = held_sync_doc(dir.path());
    let app = cold_start_pumped_while_held(dir.path(), &doc);
    doc.wait_for_readers(2);
    assert!(ui_bridge::running(&app).is_none());
    doc.let_go();
    pump_until(&app, |app| ui_bridge::running(app).is_some());
    let first = ui_bridge::running(&app).unwrap();
    assert!(
        ui_bridge::shared_folders(&app).is_some(),
        "shared folders are set up with the engine"
    );
    refresh_and_pump(&app);
    assert!(Arc::ptr_eq(&first, &ui_bridge::running(&app).unwrap()));
    app.begin_shutdown();
}

#[test]
fn sync_actions_asked_before_sync_is_ready_wait_for_it() {
    let dir = tempfile::tempdir().unwrap();
    let doc = held_sync_doc(dir.path());
    let app = coordinator(dir.path());
    let mut first = app.sync_action(SyncAction::SyncNow);
    let mut second = app.sync_action(SyncAction::SyncNow);
    assert!(matches!(first.try_recv(), Ok(None)));
    assert!(matches!(second.try_recv(), Ok(None)));
    doc.let_go();
    pump_until(&app, |app| ui_bridge::running(app).is_some());
    let deadline = Instant::now() + GIVE_UP;
    let mut answers = Vec::new();
    for reply in [&mut first, &mut second] {
        loop {
            match reply.try_recv() {
                Ok(Some(answer)) => {
                    answers.push(answer);
                    break;
                }
                Ok(None) => {
                    assert!(Instant::now() < deadline, "timed out waiting");
                    app.pump();
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => panic!("the action was dropped"),
            }
        }
    }
    assert!(
        answers.iter().all(
            |answer| !matches!(answer, SyncAnswer::Failed(why) if why.contains("isn’t available"))
        ),
        "{answers:?}"
    );
    app.begin_shutdown();
}

#[test]
fn sync_that_gets_ready_after_quit_began_is_never_started() {
    let dir = tempfile::tempdir().unwrap();
    let key = enabled_with_held_key(dir.path());
    let app = coordinator(dir.path());
    let mut waiting = app.sync_action(SyncAction::SyncNow);
    app.begin_shutdown_within(Duration::ZERO);
    key.let_go();
    let deadline = Instant::now() + GIVE_UP;
    let answer = loop {
        match waiting.try_recv() {
            Ok(Some(answer)) => break answer,
            Ok(None) => {
                assert!(Instant::now() < deadline, "timed out waiting");
                app.pump();
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(_) => panic!("the action was dropped"),
        }
    };
    assert!(matches!(answer, SyncAnswer::Failed(_)), "{answer:?}");
    assert!(ui_bridge::running(&app).is_none());
    assert!(ui_bridge::shared_folders(&app).is_none());
    let late = futures::executor::block_on(app.sync_action(SyncAction::SyncNow));
    assert!(matches!(late, Ok(SyncAnswer::Failed(_))));
}

#[test]
fn quitting_while_sync_still_gets_ready_waits_for_it_before_the_fence() {
    let dir = tempfile::tempdir().unwrap();
    let key = enabled_with_held_key(dir.path());
    let app = coordinator(dir.path());
    app.sync_command(ui::host::SyncCommand::SetType {
        data_type: "history".into(),
        on: false,
    });
    app.hold_for_quit();
    let held = drained_within(&app, Duration::from_millis(200));
    assert!(
        !held.finished,
        "a cold start still reading sync.json is unfinished work for the drain"
    );
    key.let_go();
    let done = drained_within(&app, GIVE_UP);
    assert!(
        done.finished,
        "once the cold start is built the drain finishes, so nothing it builds writes after the fence"
    );
    app.begin_shutdown();
}

#[test]
fn a_cold_start_that_ends_after_held_choices_are_saved_still_finishes_the_drain() {
    let dir = tempfile::tempdir().unwrap();
    let key = Arc::new(enabled_with_held_key(dir.path()));
    let app = coordinator(dir.path());
    app.sync_command(ui::host::SyncCommand::SetType {
        data_type: "history".into(),
        on: false,
    });
    app.hold_for_quit();
    let watched = dir.path().to_path_buf();
    let drained = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let watcher = background({
        let drained = Arc::clone(&drained);
        let key = Arc::clone(&key);
        move || {
            let saved_first = loop {
                if saved_doc(&watched)
                    .is_some_and(|saved| saved["types"]["history"] == json!(false))
                {
                    break true;
                }
                if drained.load(std::sync::atomic::Ordering::Acquire) {
                    break false;
                }
                std::thread::sleep(Duration::from_millis(5));
            };
            key.let_go();
            saved_first
        }
    });
    let done =
        ui_bridge::shutdown_saving_choices_by(&app, Instant::now(), Instant::now() + GIVE_UP);
    drained.store(true, std::sync::atomic::Ordering::Release);
    assert!(
        watcher
            .recv_timeout(GIVE_UP)
            .expect("the watcher did not release the held sync key"),
        "the held choice was saved while the cold start still waited on its key"
    );
    assert!(
        done.finished,
        "a cold start that ends inside the drain's deadline, after the held choices are saved, doesn't fail the drain"
    );
    assert_eq!(
        saved_doc(dir.path()).map(|saved| saved["types"]["history"].clone()),
        Some(json!(false)),
        "the held choice is still saved after the cold start"
    );
    app.begin_shutdown();
}

#[test]
fn a_second_drain_caller_waits_for_the_same_running_cold_start() {
    let dir = tempfile::tempdir().unwrap();
    let key = enabled_with_held_key(dir.path());
    let app = coordinator(dir.path());
    app.sync_command(ui::host::SyncCommand::SetType {
        data_type: "history".into(),
        on: false,
    });
    app.hold_for_quit();
    let first = {
        let app = app.clone();
        background(move || {
            ui_bridge::shutdown_saving_choices_by(&app, Instant::now(), Instant::now() + GIVE_UP)
        })
    };
    assert!(
        crate::common::poll_until(
            || saved_doc(dir.path()).is_some_and(|saved| saved["types"]["history"] == json!(false))
        ),
        "the first drain never saved the held choice"
    );
    assert!(matches!(
        first.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    ));
    let second = drained_within(&app, Duration::from_millis(120));
    assert!(
        !second.finished,
        "a concurrent drain caller still sees the running cold start as unfinished"
    );
    key.let_go();
    assert!(
        first
            .recv_timeout(GIVE_UP)
            .expect("the first drain did not finish after key release")
            .finished
    );
    assert!(drained_within(&app, GIVE_UP).finished);
    app.begin_shutdown();
}

#[test]
fn a_sync_choice_made_while_sync_gets_ready_reaches_the_engine() {
    let dir = tempfile::tempdir().unwrap();
    let key = enabled_with_held_key(dir.path());
    let app = coordinator(dir.path());
    assert!(ui_bridge::running(&app).is_none());
    app.sync_command(ui::host::SyncCommand::SetType {
        data_type: "history".into(),
        on: false,
    });
    key.let_go();
    pump_until(&app, |app| ui_bridge::running(app).is_some());
    pump_until(&app, |app| {
        app.sync_status().data_types.get("history") == Some(&false)
    });
    app.begin_shutdown();
}

fn saved_doc(dir: &Path) -> Option<serde_json::Value> {
    use app::sync_engine::store::{RealFs, migrate};
    let doc = migrate::current_doc(&RealFs, dir).ok()??;
    Some(doc.to_value())
}

#[test]
fn an_enabled_cold_start_unlocks_and_loads_off_the_pumping_thread() {
    let dir = tempfile::tempdir().unwrap();
    let key = enabled_with_held_key(dir.path());
    let app = cold_start_pumped_while_held(dir.path(), &key);
    assert!(ui_bridge::running(&app).is_none());
    key.let_go();
    pump_until(&app, |app| ui_bridge::running(app).is_some());
    let engine = ui_bridge::running(&app).unwrap();
    assert_ne!(
        engine.status().state,
        ui::sync_api::SyncState::Locked,
        "the key read in the background unlocks sync"
    );
    app.begin_shutdown();
}

#[test]
fn a_sync_choice_made_while_sync_gets_ready_is_saved_when_ardia_quits() {
    let dir = tempfile::tempdir().unwrap();
    let key = enabled_with_held_key(dir.path());
    let app = coordinator(dir.path());
    app.sync_command(ui::host::SyncCommand::SetType {
        data_type: "history".into(),
        on: false,
    });
    assert_eq!(
        app.sync_status().data_types.get("history"),
        Some(&false),
        "the choice shows while sync gets ready"
    );
    app.begin_shutdown_within(Duration::ZERO);
    key.let_go();
    let deadline = Instant::now() + GIVE_UP;
    let saved = loop {
        if let Some(saved) = saved_doc(dir.path())
            && saved["types"]["history"] == json!(false)
        {
            break saved;
        }
        assert!(Instant::now() < deadline, "the choice was never saved");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(saved["enabled"], json!(true), "{saved}");
}

#[test]
fn turning_off_all_open_tabs_while_sync_gets_ready_marks_the_tabs_for_retirement() {
    let dir = tempfile::tempdir().unwrap();
    let key = enabled_with_held_key(dir.path());
    let app = coordinator(dir.path());
    app.sync_command(ui::host::SyncCommand::Refresh);
    pump_until(&app, |app| !app.sync_status().profiles.is_empty());
    assert!(ui_bridge::running(&app).is_none());
    app.sync_command(ui::host::SyncCommand::SetOpenTabs(false));
    key.let_go();
    pump_until(&app, |app| ui_bridge::running(app).is_some());
    pump_until(&app, |_| {
        saved_doc(dir.path())
            .is_some_and(|doc| doc["profiles"]["default"]["tabsRetire"] == json!(true))
    });
    app.begin_shutdown();
}
