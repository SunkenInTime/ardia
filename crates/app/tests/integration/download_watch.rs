use std::sync::Arc;
use std::time::{Duration, Instant};

use app::{AppCoordinator, CoordinatorConfig};
use engine::mock::MockCall;
use engine::{BrowserEngine, MockBrowserEngine};
use serde_json::json;

use crate::common::fresh_store;

fn coordinator(engine: Arc<MockBrowserEngine>, dir: &std::path::Path) -> Arc<AppCoordinator> {
    coordinator_as(engine, dir, false)
}

fn coordinator_as(
    engine: Arc<MockBrowserEngine>,
    dir: &std::path::Path,
    scratch: bool,
) -> Arc<AppCoordinator> {
    let shared: Arc<dyn BrowserEngine> = engine;
    let store = Arc::new(fresh_store("downloads"));
    let config = CoordinatorConfig {
        data_dir: Some(dir.to_path_buf()),
        scratch,
        ..CoordinatorConfig::default()
    };
    let app = AppCoordinator::new(store, shared, config);
    app.set_waker(|| {});
    app.start();
    app
}

fn list_calls(engine: &MockBrowserEngine) -> usize {
    engine
        .calls()
        .iter()
        .filter(
            |call| matches!(call, MockCall::Service { name, .. } if name == "ac_downloads_list"),
        )
        .count()
}

#[test]
fn a_profile_that_loads_lists_its_engine_downloads_once_so_they_reach_the_store() {
    let dir = tempfile::tempdir().expect("dir");
    let engine = Arc::new(MockBrowserEngine::started());
    engine.set_service_handler("ac_downloads_list", |_, _| {
        Ok(json!({ "downloads": [{
            "id": "d1",
            "url": "https://files.example/report.pdf",
            "filename": "report.pdf",
            "path": "/tmp/report.pdf",
            "state": "complete",
            "received": 2048.0,
            "total": 2048.0,
        }] }))
    });
    let app = coordinator(engine.clone(), dir.path());
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.store().snapshot().downloads.get("d1").is_none() {
        app.pump();
        assert!(
            Instant::now() < deadline,
            "the listed download never reached the store"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let listed = list_calls(&engine);
    assert!(listed >= 1);
    for _ in 0..20 {
        app.pump();
    }
    assert_eq!(list_calls(&engine), listed, "each profile is listed once");
    let state = app.store().snapshot();
    let download = state.downloads.get("d1").expect("download");
    assert_eq!(download.filename, "report.pdf");
    assert_eq!(download.path, "/tmp/report.pdf");
}

fn set_folders(engine: &MockBrowserEngine) -> Vec<String> {
    engine
        .calls()
        .iter()
        .filter_map(|call| match call {
            MockCall::Service { name, args, .. } if name == "ac_downloads_set_settings" => args
                .get("folder")
                .and_then(|f| f.as_str())
                .map(str::to_owned),
            _ => None,
        })
        .collect()
}

fn users_downloads_engine() -> Arc<MockBrowserEngine> {
    let engine = Arc::new(MockBrowserEngine::started());
    let home = std::env::var("HOME").unwrap_or_else(|_| "/Users/someone".to_owned());
    let folder = format!("{home}/Downloads");
    engine.set_service_handler("ac_downloads_settings", move |_, _| {
        Ok(json!({ "folder": folder, "askWhereToSave": false, "managed": false }))
    });
    engine
}

fn settle(app: &AppCoordinator, engine: &MockBrowserEngine) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while list_calls(engine) == 0 {
        app.pump();
        assert!(Instant::now() < deadline, "the downloads were never listed");
        std::thread::sleep(Duration::from_millis(5));
    }
    for _ in 0..10 {
        app.pump();
    }
}

#[test]
fn a_scratch_data_dir_downloads_into_its_own_downloads_folder_never_the_users() {
    let dir = tempfile::tempdir().expect("dir");
    let engine = users_downloads_engine();
    let app = coordinator_as(engine.clone(), dir.path(), true);
    settle(&app, &engine);
    let target = dir.path().join("Downloads");
    assert_eq!(
        set_folders(&engine),
        vec![target.to_string_lossy().into_owned()]
    );
    assert!(target.is_dir(), "the scratch download folder exists");
}

#[test]
fn the_installed_data_dir_keeps_its_download_folder() {
    let dir = tempfile::tempdir().expect("dir");
    let engine = users_downloads_engine();
    let app = coordinator_as(engine.clone(), dir.path(), false);
    settle(&app, &engine);
    assert!(set_folders(&engine).is_empty());
    assert!(!dir.path().join("Downloads").exists());
}

#[test]
fn listed_engine_downloads_stay_newest_first_in_the_store() {
    let dir = tempfile::tempdir().expect("dir");
    let engine = Arc::new(MockBrowserEngine::started());
    engine.set_service_handler("ac_downloads_list", |_, _| {
        Ok(json!({ "downloads": [
            {
                "id": "newest",
                "url": "https://files.example/newest.pdf",
                "filename": "newest.pdf",
                "path": "/tmp/newest.pdf",
                "state": "complete",
                "received": 2048.0,
                "total": 2048.0,
                "startTime": 3_000.0,
            },
            {
                "id": "middle",
                "url": "https://files.example/middle.pdf",
                "filename": "middle.pdf",
                "path": "/tmp/middle.pdf",
                "state": "complete",
                "received": 2048.0,
                "total": 2048.0,
                "startTime": 2_000.0,
            },
            {
                "id": "oldest",
                "url": "https://files.example/oldest.pdf",
                "filename": "oldest.pdf",
                "path": "/tmp/oldest.pdf",
                "state": "complete",
                "received": 2048.0,
                "total": 2048.0,
                "startTime": 1_000.0,
            },
        ] }))
    });
    let app = coordinator(engine, dir.path());
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.store().snapshot().downloads.len() < 3 {
        app.pump();
        assert!(
            Instant::now() < deadline,
            "the listed downloads never reached the store"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let state = app.store().snapshot();
    let ids: Vec<&str> = state
        .downloads
        .items()
        .iter()
        .map(|d| d.id.as_str())
        .collect();
    assert_eq!(ids, ["newest", "middle", "oldest"]);
}

#[test]
fn listed_engine_downloads_stay_newest_first_when_newest_arrived_before_listing() {
    let dir = tempfile::tempdir().expect("dir");
    let engine = Arc::new(MockBrowserEngine::started());
    engine.set_service_handler("ac_downloads_list", |_, _| {
        Ok(json!({ "downloads": [
            {
                "id": "newest",
                "url": "https://files.example/newest.pdf",
                "filename": "newest.pdf",
                "path": "/tmp/newest.pdf",
                "state": "complete",
                "received": 2048.0,
                "total": 2048.0,
                "startTime": 3_000.0,
            },
            {
                "id": "oldest",
                "url": "https://files.example/oldest.pdf",
                "filename": "oldest.pdf",
                "path": "/tmp/oldest.pdf",
                "state": "complete",
                "received": 2048.0,
                "total": 2048.0,
                "startTime": 1_000.0,
            },
        ] }))
    });
    let shared: Arc<dyn BrowserEngine> = engine;
    let store = Arc::new(fresh_store("downloads"));
    let live: state::downloads::Download = serde_json::from_value(json!({
        "id": "newest",
        "url": "https://files.example/newest.pdf",
        "filename": "newest.pdf",
        "path": "/tmp/newest.pdf",
        "state": "downloading",
        "received": 512.0,
        "total": 2048.0,
        "startTime": 3_000.0,
    }))
    .expect("download");
    store
        .dispatch(state::Action::UpsertDownload {
            download: Box::new(live),
        })
        .expect("live download stored");
    let config = CoordinatorConfig {
        data_dir: Some(dir.path().to_path_buf()),
        ..CoordinatorConfig::default()
    };
    let app = AppCoordinator::new(store, shared, config);
    app.set_waker(|| {});
    app.start();
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.store().snapshot().downloads.len() < 2 {
        app.pump();
        assert!(
            Instant::now() < deadline,
            "the listed downloads never reached the store"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let state = app.store().snapshot();
    let ids: Vec<&str> = state
        .downloads
        .items()
        .iter()
        .map(|d| d.id.as_str())
        .collect();
    assert_eq!(ids, ["newest", "oldest"]);
}
