use std::sync::Arc;

use app::{AppCoordinator, CoordinatorConfig};
use engine::{BrowserEngine, MockBrowserEngine};
use serde_json::json;
use state::WindowId;
use state::actions::{Action, NewTab};
use state::settings::SettingsPatch;
use state::windows::WindowKind;
use ui::UiHost;

use crate::common::{fresh_store, pump};

fn coordinator() -> Arc<AppCoordinator> {
    let store = Arc::new(fresh_store("close-counts"));
    let engine: Arc<dyn BrowserEngine> = Arc::new(MockBrowserEngine::started());
    let app = AppCoordinator::new(store, engine, CoordinatorConfig::default());
    app.set_waker(|| {});
    app.start();
    pump(&app);
    app
}

fn default_window(app: &AppCoordinator) -> Option<WindowId> {
    let state = app.store().snapshot();
    let default = state.settings.default_profile_id.clone();
    state
        .window_order
        .iter()
        .find(|id| {
            state
                .window(id.as_str())
                .is_some_and(|w| w.kind == WindowKind::Main && w.profile_id.as_str() == default)
        })
        .cloned()
}

fn window_with_two_pages(app: &AppCoordinator) -> WindowId {
    let window = default_window(app).unwrap_or_else(|| {
        app.dispatch_action(Action::OpenWindow {
            kind: WindowKind::Main,
            profile: None,
            url: None,
            frame: None,
        })
        .expect("a window opens")
        .window
        .expect("a window")
    });
    for url in ["https://one.example/", "https://two.example/"] {
        app.dispatch_action(Action::NewTab {
            window: window.clone(),
            tab: NewTab {
                url: Some(url.into()),
                ..NewTab::default()
            },
        })
        .expect("a tab opens");
    }
    pump(app);
    window
}

fn field(fields: &serde_json::Map<String, serde_json::Value>, name: &str) -> u64 {
    fields
        .get(name)
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0)
}

fn kept(fields: &serde_json::Map<String, serde_json::Value>) -> u64 {
    field(fields, "window_close_tabs_kept")
}

struct Sharing {
    client: Arc<telemetry::Client>,
    on: Option<telemetry::Consent>,
    _dir: tempfile::TempDir,
    _scope: telemetry::scope::Entered,
}

fn sharing_on(epoch: &str) -> Sharing {
    let scope = telemetry::scope::isolated();
    let dir = tempfile::tempdir().expect("dir");
    std::fs::write(
        dir.path().join("telemetry.json"),
        json!({"version": 2, "sharing": true, "installId": "11111111-2222-4333-8444-555555555561", "decidedAt": 1, "askDoneAt": 1, "epoch": epoch}).to_string(),
    )
    .expect("doc");
    let (client, _) = telemetry::client::start(telemetry::Config {
        data_dir: dir.path().to_path_buf(),
        info: telemetry::AppInfo {
            isolated: true,
            ..telemetry::AppInfo::default()
        },
        url: None,
        poster: None,
        continuing: true,
        launch_props: serde_json::Map::new(),
    });
    let on = telemetry::consent_now();
    assert!(on.is_some(), "sharing is on for this test");
    Sharing {
        client,
        on,
        _dir: dir,
        _scope: scope,
    }
}

impl Drop for Sharing {
    fn drop(&mut self) {
        telemetry::client::stop();
    }
}

#[test]
fn a_closed_window_counts_the_tabs_its_heir_keeps_under_the_consent_it_closed_in() {
    let sharing = sharing_on("window-close-counts");
    let (client, on) = (sharing.client.clone(), sharing.on.clone());
    let app = coordinator();
    let work = app
        .dispatch_action(Action::CreateProfile {
            name: "Work".into(),
            color: None,
            icon: None,
        })
        .expect("a profile")
        .profile
        .expect("a profile id");
    app.dispatch_action(Action::OpenWindow {
        kind: WindowKind::Main,
        profile: Some(work),
        url: None,
        frame: None,
    })
    .expect("the heir window opens");
    app.dispatch_action(Action::UpdateSettings {
        patch: SettingsPatch::new().set("shareTabsAcrossWindows", true),
        from_sync: false,
    })
    .expect("tabs are shared");
    pump(&app);
    let _ = telemetry::counts::take(on.as_ref());

    let first = window_with_two_pages(&app);
    app.dispatch(Action::CloseWindow {
        window: first.clone(),
    });
    pump(&app);
    assert!(app.store().snapshot().window(first.as_str()).is_none());
    assert_eq!(kept(&telemetry::counts::take(on.as_ref())), 2);

    let second = window_with_two_pages(&app);
    app.dispatch(Action::CloseWindow {
        window: second.clone(),
    });
    client.set_sharing(false, telemetry::SharingSource::Settings, None);
    client.set_sharing(true, telemetry::SharingSource::Settings, None);
    let later = telemetry::consent_now();
    assert!(later.is_some() && later != on);
    pump(&app);
    assert!(app.store().snapshot().window(second.as_str()).is_none());
    assert_eq!(
        kept(&telemetry::counts::take(later.as_ref())),
        0,
        "a close begun before sharing was turned off and on again isn't counted after"
    );
    app.begin_shutdown();
}

#[test]
fn blocked_autoplay_is_counted_at_most_once_a_second_per_tab() {
    let sharing = sharing_on("autoplay-blocked");
    let engine = Arc::new(MockBrowserEngine::started());
    let store = Arc::new(fresh_store("autoplay-counts"));
    let shared: Arc<dyn BrowserEngine> = engine.clone();
    let app = AppCoordinator::new(store, shared, CoordinatorConfig::default());
    app.set_waker(|| {});
    app.start();
    pump(&app);
    let window = window_with_two_pages(&app);
    let tab = app
        .store()
        .snapshot()
        .active_tab(window.as_str())
        .map(|t| t.id.clone())
        .expect("an active tab");
    let engine_tab = app.engine_tab(&tab).expect("the tab is live");
    let blocked = |count: serde_json::Value| engine::EngineEvent::PageMessage {
        tab: engine_tab,
        message: engine::PageMessage {
            kind: "autoplayBlocked".into(),
            json: json!({ "count": count }).to_string(),
            frame_id: String::new(),
            main_frame: true,
            origin: None,
        },
    };
    let taken = || telemetry::counts::take(sharing.on.as_ref());
    let _ = taken();
    engine.emit(blocked(json!(3)));
    engine.emit(blocked(json!(5)));
    pump(&app);
    assert_eq!(
        field(&taken(), "autoplay_plays_blocked"),
        3,
        "a second report within a second is dropped like the old engine did"
    );
    std::thread::sleep(app::media::AUTOPLAY_BLOCKED_EVERY);
    engine.emit(blocked(json!(400)));
    pump(&app);
    assert_eq!(field(&taken(), "autoplay_plays_blocked"), 20);
    std::thread::sleep(app::media::AUTOPLAY_BLOCKED_EVERY);
    engine.emit(blocked(json!(true)));
    engine.emit(blocked(json!(0)));
    pump(&app);
    assert_eq!(field(&taken(), "autoplay_plays_blocked"), 0);
    app.begin_shutdown();
}

fn tab_at(app: &AppCoordinator, window: &WindowId, url: &str) -> state::TabId {
    app.store()
        .snapshot()
        .tabs
        .values()
        .find(|tab| tab.window_id == *window && tab.url == url)
        .map(|tab| tab.id.clone())
        .expect("the tab is open")
}

fn switch_with_side_panel(app: &AppCoordinator, window: &WindowId, tab: &state::TabId) {
    app.dispatch(Action::ActivateTab { tab: tab.clone() });
    pump(app);
    let _ = app.side_panel(window);
    pump(app);
}

fn kept_panels(on: Option<&telemetry::Consent>) -> u64 {
    field(&telemetry::counts::take(on), "side_panels_kept_on_switch")
}

#[test]
fn going_back_to_a_tab_whose_side_panel_kept_running_is_counted_once_per_return() {
    let sharing = sharing_on("side-panel-kept");
    let on = sharing.on.clone();
    let app = coordinator();
    let window = window_with_two_pages(&app);
    let one = tab_at(&app, &window, "https://one.example/");
    let two = tab_at(&app, &window, "https://two.example/");
    switch_with_side_panel(&app, &window, &one);
    app.extension_command(ui::host::ExtensionCommand::ToggleSidePanel {
        window: window.clone(),
        extension_id: "a".into(),
    });
    pump(&app);
    assert!(app.side_panel(&window).is_some(), "the side panel opens");
    let _ = telemetry::counts::take(on.as_ref());

    switch_with_side_panel(&app, &window, &two);
    assert_eq!(
        kept_panels(on.as_ref()),
        0,
        "a tab seeing the panel for the first time had nothing kept"
    );

    switch_with_side_panel(&app, &window, &one);
    assert_eq!(kept_panels(on.as_ref()), 1);

    switch_with_side_panel(&app, &window, &two);
    assert_eq!(kept_panels(on.as_ref()), 1);
    app.begin_shutdown();
}

#[test]
fn a_new_tab_with_nothing_saved_isnt_counted_as_missing_its_history() {
    let sharing = sharing_on("launch-history-counts");
    let on = sharing.on.clone();
    let app = coordinator();
    window_with_two_pages(&app);
    let counts = telemetry::counts::take(on.as_ref());
    assert_eq!(field(&counts, "launch_history_missing"), 0);
    assert_eq!(field(&counts, "launch_history_restored"), 0);
    app.begin_shutdown();
}

fn engine_counts_app(launch: &str) -> (Arc<MockBrowserEngine>, Arc<AppCoordinator>) {
    let engine = Arc::new(MockBrowserEngine::started());
    let store = Arc::new(fresh_store(launch));
    let shared: Arc<dyn BrowserEngine> = engine.clone();
    let app = AppCoordinator::new(store, shared, CoordinatorConfig::default());
    app.set_waker(|| {});
    app.start();
    pump(&app);
    (engine, app)
}

fn engine_counts(at: serde_json::Value, counts: serde_json::Value) -> engine::EngineEvent {
    engine::EngineEvent::Service(engine::ServiceEvent {
        topic: "engine.counts".into(),
        profile: None,
        off_the_record: false,
        payload: json!({ "at": at, "counts": counts }),
    })
}

fn after_a_tick() -> i64 {
    std::thread::sleep(std::time::Duration::from_millis(5));
    let at = telemetry::consent::engine_clock_ms();
    std::thread::sleep(std::time::Duration::from_millis(5));
    at
}

#[test]
fn the_engines_kept_frame_and_memory_saver_counts_are_added_under_the_consent_they_arrived_in() {
    let sharing = sharing_on("engine-counts");
    let (engine, app) = engine_counts_app("engine-counts");
    let taken = || telemetry::counts::take(sharing.on.as_ref());
    let _ = taken();
    let at = after_a_tick();
    engine.emit(engine_counts(
        json!(at),
        json!({
            "keptFramesHeld": 3,
            "keptFramesReleasedAtLimit": 1,
            "keptFramesReleasedUnderPressure": 2,
            "memorySaverKeptPageRearms": 4,
            "somethingElse": 9,
        }),
    ));
    engine.emit(engine_counts(
        json!(at as f64 + 0.25),
        json!({ "keptFramesHeld": 2 }),
    ));
    pump(&app);
    let sent = taken();
    assert_eq!(field(&sent, "kept_frames_held"), 5);
    assert_eq!(field(&sent, "kept_frames_released_at_limit"), 1);
    assert_eq!(field(&sent, "kept_frames_released_under_pressure"), 2);
    assert_eq!(field(&sent, "memory_saver_kept_tab_rearms"), 4);
    assert!(!sent.contains_key("somethingElse"));
    engine.emit(engine_counts(
        json!(at),
        json!({
            "keptFramesHeld": -1,
            "keptFramesReleasedAtLimit": "7",
            "keptFramesReleasedUnderPressure": 1e12,
            "memorySaverKeptPageRearms": u64::MAX,
        }),
    ));
    engine.emit(engine_counts(json!(at), json!(["keptFramesHeld"])));
    engine.emit(engine_counts(json!("soon"), json!({ "keptFramesHeld": 1 })));
    engine.emit(engine::EngineEvent::Service(engine::ServiceEvent {
        topic: "engine.counts".into(),
        profile: None,
        off_the_record: false,
        payload: json!({ "counts": { "keptFramesHeld": 1 } }),
    }));
    pump(&app);
    let sent = taken();
    assert_eq!(field(&sent, "kept_frames_held"), 0);
    assert_eq!(field(&sent, "kept_frames_released_at_limit"), 0);
    assert_eq!(field(&sent, "kept_frames_released_under_pressure"), 0);
    assert_eq!(field(&sent, "memory_saver_kept_tab_rearms"), 10_000);
    app.begin_shutdown();
}

#[test]
fn an_engine_count_made_while_sharing_was_off_is_dropped_when_it_arrives_after_sharing_turns_on() {
    let sharing = sharing_on("engine-counts-gap");
    let (engine, app) = engine_counts_app("engine-counts-gap");
    sharing
        .client
        .set_sharing(false, telemetry::SharingSource::Settings, None);
    let while_off = after_a_tick();
    sharing
        .client
        .set_sharing(true, telemetry::SharingSource::Settings, None);
    let on = telemetry::consent_now();
    assert!(on.is_some(), "sharing is back on");
    let _ = telemetry::counts::take(on.as_ref());
    engine.emit(engine_counts(
        json!(while_off),
        json!({ "keptFramesHeld": 1, "memorySaverKeptPageRearms": 1 }),
    ));
    pump(&app);
    let sent = telemetry::counts::take(on.as_ref());
    assert_eq!(
        field(&sent, "kept_frames_held"),
        0,
        "a hold made while sharing was off never counts under the period that began after it"
    );
    assert_eq!(field(&sent, "memory_saver_kept_tab_rearms"), 0);
    let since_on = after_a_tick();
    engine.emit(engine_counts(
        json!(since_on),
        json!({ "keptFramesHeld": 1 }),
    ));
    pump(&app);
    let sent = telemetry::counts::take(on.as_ref());
    assert_eq!(field(&sent, "kept_frames_held"), 1);
    app.begin_shutdown();
}
