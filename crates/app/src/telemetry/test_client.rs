use std::sync::Arc;

use serde_json::{Map, Value, json};

pub(crate) use telemetry::test_client::*;

pub(crate) fn count_field(counts: &Map<String, Value>, name: &str) -> u64 {
    counts.get(name).and_then(Value::as_u64).unwrap_or(0)
}

#[test]
fn launches_say_which_engine_the_app_was_built_against_only_by_the_known_names() {
    for known in ["exact", "nearest", "local", "unknown"] {
        assert_eq!(super::launch_props(Some(known))["engine_match"], known);
    }
    for odd in [
        None,
        Some(""),
        Some("EXACT"),
        Some("nearest "),
        Some("09fc41004ed8"),
    ] {
        assert!(
            super::launch_props(odd).get("engine_match").is_none(),
            "{odd:?}"
        );
    }
    assert!(super::launch_props(None).contains_key("memory_gb"));
}

#[test]
fn a_restarted_test_client_carries_no_counts_from_the_last_one() {
    let first = start(true);
    telemetry::counts::add_for(telemetry::consent_now().as_ref(), "cli_control_restored", 1);
    drop(first);
    let _second = start(true);
    let counts = telemetry::counts::take(telemetry::consent_now().as_ref());
    assert_eq!(counts.get("cli_control_restored"), None);
}

#[test]
fn webkit_counts_from_before_an_anonymous_id_reset_never_land_in_the_new_period() {
    let started = start(true);
    let first = telemetry::consent_now();
    super::webkit_counts(first.as_ref());
    crate::webkit::telemetry::note_webkit_count("notification");
    crate::webkit::telemetry::note_webkit_media_fault("media_error_decode", false, false);
    started.client.replace_install_id();
    let next = telemetry::consent_now();
    assert_ne!(first, next);
    let fields = super::webkit_counts(next.as_ref());
    assert_eq!(
        fields
            .get("webkit_notifications")
            .and_then(|v| v.as_u64())
            .unwrap_or(0),
        0
    );
    assert!(fields.get("webkit_fault_media_error_decode").is_none());
    crate::webkit::telemetry::note_webkit_count("notification");
    let fields = super::webkit_counts(next.as_ref());
    assert_eq!(fields["webkit_notifications"], 1);
}

#[test]
fn the_watch_ended_notice_waits_for_a_window_and_shows_once() {
    let started = start(true);
    started.client.save_fields(Map::from_iter([(
        "watchEndedNotice".to_owned(),
        json!("FB-7"),
    )]));
    let store = crate::test_fixtures::fresh_store(state::ids::IdGen::with_launch("watch-notice"));
    assert!(!super::show_watch_notice(&store));
    assert_eq!(
        started.client.saved_text("watchEndedNotice").as_deref(),
        Some("FB-7")
    );
    let window = store
        .dispatch(state::Action::OpenWindow {
            kind: state::windows::WindowKind::Main,
            profile: None,
            url: Some("https://a.example/".into()),
            frame: None,
        })
        .unwrap()
        .window
        .unwrap();
    assert!(super::show_watch_notice(&store));
    assert!(!super::show_watch_notice(&store));
    assert_eq!(started.client.saved_text("watchEndedNotice"), None);
    let state = store.snapshot();
    let toasts = &state.window(window.as_str()).unwrap().chrome.toasts;
    assert_eq!(toasts.len(), 1);
    assert_eq!(
        toasts[0].message,
        "Sharing is off again\nThe 14 days you shared for FB-7 are over. Thanks for helping fix it."
    );
    assert_eq!(toasts[0].action.as_deref(), Some("openSettings:general"));
}

#[test]
fn a_watch_that_ends_while_a_window_is_focused_shows_its_notice_and_clears_the_settings_row() {
    let started = start(false);
    let store = Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("watch-focused"),
    ));
    let engine: Arc<dyn engine::BrowserEngine> = Arc::new(engine::MockBrowserEngine::started());
    let app = crate::coordinator::AppCoordinator::new(
        store.clone(),
        engine,
        crate::coordinator::CoordinatorConfig {
            data_dir: Some(started.client.data_dir().to_path_buf()),
            ..crate::coordinator::CoordinatorConfig::default()
        },
    );
    app.start();
    app.pump();
    let window = store
        .dispatch(state::Action::OpenWindow {
            kind: state::windows::WindowKind::Main,
            profile: None,
            url: Some("https://a.example/".into()),
            frame: None,
        })
        .unwrap()
        .window
        .unwrap();
    super::follow_watch_changes(&app);
    app.pump();
    started.client.start_watch("FB-33", 14);
    let query = ui::settings::data::SettingsQuery::SavedInstallId;
    app.refresh_settings_values(vec![query.clone()]);
    let watching = |app: &crate::coordinator::AppCoordinator| {
        app.cached_settings_value(&query)
            .as_ref()
            .and_then(ui::settings::data::watch_status)
            .is_some()
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !watching(&app) && std::time::Instant::now() < deadline {
        app.pump();
        app.poll_parked();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(watching(&app));
    let now = state::store::now_ms();
    started.client.save_fields(Map::from_iter([
        ("watchUntil".to_owned(), json!(now - 1)),
        ("sharingUntil".to_owned(), json!(now - 1)),
    ]));
    started.client.check_watch(|| now);
    let toasts = |store: &state::BrowserStore| {
        store
            .snapshot()
            .window(window.as_str())
            .map_or(0, |w| w.chrome.toasts.len())
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while (toasts(&store) == 0 || watching(&app)) && std::time::Instant::now() < deadline {
        app.pump();
        app.poll_parked();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(
        toasts(&store),
        1,
        "the ended notice waited for a focus change"
    );
    assert!(!watching(&app), "Settings kept the ended watch's row");
    assert_eq!(started.client.saved_text("watchEndedNotice"), None);
}

#[test]
fn freeze_event_activities_survive_telemetry_sanitization_without_host_masking() {
    for span in profile::Span::ALL {
        let hang = profile::Hang {
            at_ns: 1,
            us: 600_000,
            culprit: span.name(),
            ..profile::Hang::default()
        };
        let raw = profile::report::freeze_event(&hang, std::time::Duration::from_secs(10));
        let clean = telemetry::sanitize::clean_properties(&raw);
        let expected = profile::field_name(span.name());
        assert_eq!(
            clean.get("activity").and_then(serde_json::Value::as_str),
            Some(expected.as_str())
        );
    }
    for slot in profile::FrameSlot::ALL {
        let name = slot.trace_name(profile::FrameMetric::Frame);
        let hang = profile::Hang {
            at_ns: 1,
            us: 600_000,
            culprit: name,
            ..profile::Hang::default()
        };
        let raw = profile::report::freeze_event(&hang, std::time::Duration::from_secs(10));
        let clean = telemetry::sanitize::clean_properties(&raw);
        let expected = profile::field_name(name);
        assert_eq!(
            clean.get("activity").and_then(serde_json::Value::as_str),
            Some(expected.as_str())
        );
    }
}
