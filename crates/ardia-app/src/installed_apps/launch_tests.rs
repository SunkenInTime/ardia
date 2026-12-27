use crate::coordinator::AppCoordinator;
use crate::installed_apps::InstalledApp;
use std::path::PathBuf;
use std::time::{Duration, Instant};
#[test]
fn a_failed_app_launch_runs_the_fallback_instead_of_losing_the_link() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let store = std::sync::Arc::new(ardia_state::BrowserStore::in_memory(
        ardia_ui::mock::fresh_state(),
        ardia_state::ids::IdGen::with_launch("installed-apps-launch"),
    ));
    let mock = std::sync::Arc::new(ardia_engine::MockBrowserEngine::started());
    mock.set_service_handler("ac_web_apps_launch", |_, _| {
        Err(ardia_engine::EngineError::failed("the app refused"))
    });
    let app = AppCoordinator::new(
        store,
        mock,
        crate::coordinator::CoordinatorConfig::default(),
    );
    app.start();
    app.pump();
    let profile = app.store().snapshot().profile_order[0].clone();
    let app_entry = InstalledApp {
        name: "YouTube".into(),
        path: Some(PathBuf::from("/Applications/YouTube.app")),
        app_id: Some("ytapp".into()),
        profile_folder: Some("Default".into()),
    };
    let fell_back = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let marked = fell_back.clone();
    let opened = app.open_link_in_installed_app(
        "https://www.youtube.com/watch?v=1",
        &app_entry,
        &profile,
        "links_opened_in_apps",
        |_| panic!("a failed launch must not count as opened"),
        move |_| {
            marked.store(true, std::sync::atomic::Ordering::SeqCst);
        },
    );
    assert!(opened, "the launch starts");
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        app.pump();
        app.poll_parked();
        if fell_back.load(std::sync::atomic::Ordering::SeqCst) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        fell_back.load(std::sync::atomic::Ordering::SeqCst),
        "a failed launch must run the fallback"
    );
}

#[test]
fn a_link_finds_its_app_right_away_and_launches_it_through_the_engine() {
    if ardia_platform::OsKind::current().is_mac() {
        return;
    }
    let _scope = crate::control_scope::ControlScope::isolated();
    let store = std::sync::Arc::new(ardia_state::BrowserStore::in_memory(
        ardia_ui::mock::fresh_state(),
        ardia_state::ids::IdGen::with_launch("installed-apps-engine"),
    ));
    let mock = std::sync::Arc::new(ardia_engine::MockBrowserEngine::started());
    mock.set_service_handler("ac_web_apps_for_link", |_, args| {
        let ours = args["url"]
            .as_str()
            .is_some_and(|url| url.starts_with("https://notes.test/app/"));
        Ok(serde_json::json!({
            "app": ours.then(|| serde_json::json!({ "id": "notes", "name": "Notes" }))
        }))
    });
    let launched = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
    let seen = launched.clone();
    mock.set_service_handler("ac_web_apps_launch", move |_, args| {
        seen.lock().push((
            args["appId"].as_str().unwrap_or_default().to_owned(),
            args["url"].as_str().unwrap_or_default().to_owned(),
        ));
        Ok(serde_json::json!({ "container": 1 }))
    });
    let app = AppCoordinator::new(
        store,
        mock,
        crate::coordinator::CoordinatorConfig::default(),
    );
    app.start();
    app.pump();
    let profile = app.store().snapshot().profile_order[0].clone();
    let _ = app.resolve_profile(&profile);
    app.pump();
    assert_eq!(
        app.installed_app_for_profile(&profile, "https://notes.test/other"),
        None
    );
    let url = "https://notes.test/app/today?from=mail";
    let found = app
        .installed_app_for_profile(&profile, url)
        .expect("the engine answers before the click is placed");
    assert_eq!((found.name.as_str(), found.path.as_ref()), ("Notes", None));
    assert!(app.open_installed_app(&found, &profile, url, |_| panic!("the app opened")));
    app.pump();
    assert_eq!(
        launched.lock().as_slice(),
        [("notes".to_owned(), url.to_owned())]
    );
}
