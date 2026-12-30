use serde_json::Value;
use state::automation_rules::parse_hooks_text;

use super::*;

const ROUTE: &str =
    r#"{"hooks": [{"name": "Work", "on": "link.opening", "route": {"profile": "Work"}}]}"#;
const TWO: &str = r#"{"hooks": [{"name": "Work", "on": "link.opening", "route": {"profile": "Work"}}, {"name": "Home", "on": "link.opening", "route": {"profile": "Home"}}]}"#;

fn rules(text: &str) -> Vec<ApprovalRule> {
    parse_hooks_text(text)
        .hooks
        .iter()
        .filter_map(approval_for)
        .collect()
}

fn deferred() -> u64 {
    telemetry::counts::take(telemetry::consent_now().as_ref())
        .get("approval_notices_deferred")
        .and_then(Value::as_u64)
        .unwrap_or(0)
}

#[test]
fn notices_wait_for_a_window_and_then_name_what_still_waits() {
    let _started = crate::telemetry::test_client::start(true);
    let window = WindowId::new("w-1");
    let approvals = Approvals::default();
    let mut notices = Notices::default();
    deferred();
    let route = rules(ROUTE);
    let fresh = notices.offer(HOOKS_FILE, &route, &approvals);
    assert_eq!(fresh.len(), 1);
    assert_eq!(
        notices.notice(HOOKS_FILE, &fresh, Some(window.clone())),
        None
    );
    assert_eq!(deferred(), 1, "held before the first window");
    assert!(
        notices.offer(HOOKS_FILE, &route, &approvals).is_empty(),
        "offered once"
    );
    let launch: Vec<ApprovalRule> = ["openSettings".to_owned()]
        .iter()
        .filter_map(|e| launch_action_approval(e))
        .collect();
    let fresh = notices.offer(CONFIG_FILE, &launch, &approvals);
    assert_eq!(notices.notice(CONFIG_FILE, &fresh, None), None);
    assert_eq!(deferred(), 1);
    assert_eq!(notices.release(None, &[]), None);
    assert!(notices.waiting_release(), "kept until a window shows");
    let waiting: Vec<ApprovalRule> = route.iter().chain(launch.iter()).cloned().collect();
    assert_eq!(
        notices.release(Some(window.clone()), &waiting),
        Some(Notice {
            window: window.clone(),
            message: "hooks.json, config.json: 2 automation rules wait for your approval\nSettings › Advanced › Automation".into(),
        })
    );
    assert!(!notices.waiting_release());
    let two = rules(TWO);
    let fresh = notices.offer(HOOKS_FILE, &two, &approvals);
    assert_eq!(
        notices.notice(HOOKS_FILE, &fresh, Some(window.clone())),
        Some(Notice {
            window,
            message: "hooks.json: “Home” waits for your approval\nSettings › Advanced › Automation"
                .into(),
        }),
        "only the new rule, shown at once"
    );
    assert_eq!(deferred(), 0);
}

#[test]
fn a_rule_approved_or_removed_before_the_window_isnt_announced() {
    let window = WindowId::new("w-1");
    let route = rules(ROUTE);
    let mut approvals = Approvals::default();
    let mut notices = Notices::default();
    let fresh = notices.offer(HOOKS_FILE, &route, &approvals);
    assert_eq!(notices.notice(HOOKS_FILE, &fresh, None), None);
    approvals.approve(route[0].clone(), 1.0);
    assert_eq!(
        notices.release(Some(window), &approvals.pending(&route)),
        None
    );
    assert!(
        notices.offer(HOOKS_FILE, &route, &approvals).is_empty(),
        "approved rules are never fresh"
    );
    let mut removed = Approvals::default();
    removed.remove(&route[0].key);
    let mut later = Notices::default();
    assert!(
        later.offer(HOOKS_FILE, &route, &removed).is_empty(),
        "dismissed rules stay quiet"
    );
}

#[test]
fn the_launch_check_holds_the_notice_and_the_first_window_shows_it() {
    let _started = crate::telemetry::test_client::start(true);
    let (_dir, app) = crate::automation_rules::tests::coordinator_with_hooks(ROUTE);
    app.store()
        .dispatch(Action::OpenWindow {
            kind: state::windows::WindowKind::Main,
            profile: None,
            url: None,
            frame: None,
        })
        .expect("a window");
    let window = notice_window(&app.store().snapshot()).expect("a window");
    let toasts = || {
        app.store()
            .snapshot()
            .window(window.as_str())
            .map(|w| w.chrome.toasts.iter().cloned().collect::<Vec<_>>())
            .unwrap_or_default()
    };
    deferred();
    app.check_approval_notices(true);
    assert!(toasts().is_empty());
    assert_eq!(deferred(), 1);
    app.release_approval_notices();
    let shown = toasts();
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(
        shown[0].message,
        "hooks.json: “Work” waits for your approval\nSettings › Advanced › Automation"
    );
    assert_eq!(shown[0].icon.as_deref(), Some(ICON));
    assert_eq!(shown[0].expires_at, Some(shown[0].created_at + TOAST_MS));
    app.release_approval_notices();
    app.check_approval_notices(false);
    assert_eq!(toasts().len(), 1, "announced once");
    let hooks = app
        .rule_dirs()
        .map(|(config, _)| config.join(HOOKS_FILE))
        .expect("a config folder");
    std::fs::write(&hooks, TWO).expect("hooks");
    app.check_approval_notices(false);
    let shown = toasts();
    assert_eq!(shown.len(), 2, "{shown:?}");
    assert_eq!(
        shown[1].message,
        "hooks.json: “Home” waits for your approval\nSettings › Advanced › Automation"
    );
}

#[test]
fn both_files_waiting_at_once_share_one_toast() {
    let window = WindowId::new("w-1");
    let approvals = Approvals::default();
    let mut notices = Notices::default();
    assert_eq!(notices.release(Some(window.clone()), &[]), None);
    let route = rules(ROUTE);
    let launch: Vec<ApprovalRule> = ["openSettings".to_owned()]
        .iter()
        .filter_map(|e| launch_action_approval(e))
        .collect();
    let fresh = vec![
        (HOOKS_FILE, notices.offer(HOOKS_FILE, &route, &approvals)),
        (CONFIG_FILE, notices.offer(CONFIG_FILE, &launch, &approvals)),
    ];
    assert_eq!(
        notices.notice_all(fresh, Some(window.clone())),
        Some(Notice {
            window,
            message: format!(
                "hooks.json, config.json: {} automation rules wait for your approval\nSettings › Advanced › Automation",
                route.len() + launch.len()
            ),
        })
    );
    assert!(!notices.waiting_release());
}

#[test]
fn a_launch_action_set_by_config_after_the_launch_check_is_still_announced() {
    let _started = crate::telemetry::test_client::start(true);
    let (_dir, app) = crate::automation_rules::tests::coordinator_with_hooks(r#"{"hooks": []}"#);
    app.store()
        .dispatch(Action::OpenWindow {
            kind: state::windows::WindowKind::Main,
            profile: None,
            url: None,
            frame: None,
        })
        .expect("a window");
    let window = notice_window(&app.store().snapshot()).expect("a window");
    app.check_approval_notices(true);
    app.release_approval_notices();
    app.apply_config_settings(
        &[(
            "launchActions".to_owned(),
            serde_json::json!(["openSettings"]),
        )],
        app.store().snapshot().settings_edits.clone(),
    );
    let shown: Vec<String> = app
        .store()
        .snapshot()
        .window(window.as_str())
        .map(|w| w.chrome.toasts.iter().map(|t| t.message.clone()).collect())
        .unwrap_or_default();
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert!(
        shown[0].starts_with("config.json: “launchActions: openSettings” waits"),
        "{shown:?}"
    );
}
