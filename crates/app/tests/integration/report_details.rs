use std::sync::Arc;

use app::report::ReportHub;
use serde_json::Value;
use state::ids::IdGen;
use state::persistence::session::{LoadOptions, SessionData};
use state::windows::WindowKind;
use state::{Action, BrowserState, BrowserStore};
use ui::report::state::{AttachmentKey, ReportCommand, ReportSource};

#[test]
fn a_report_carries_system_info_and_settings_only_while_their_switches_are_on() {
    let store = Arc::new(BrowserStore::in_memory(
        BrowserState::from_session(
            SessionData::fresh(LoadOptions::default()),
            1_795_000_000_000,
        ),
        IdGen::with_launch("report-details"),
    ));
    let window = store
        .dispatch(Action::OpenWindow {
            kind: WindowKind::Main,
            profile: None,
            url: None,
            frame: None,
        })
        .expect("window")
        .window
        .expect("id");
    let hub = ReportHub::new(None, Some(store), None, None);
    hub.command(ReportCommand::Open {
        window,
        source: ReportSource::Menu,
    });
    let previewed = || {
        hub.command(ReportCommand::SetPreview(true));
        let text = hub.view().payload_preview.clone().expect("preview");
        serde_json::from_str::<Value>(&text).expect("json")["diagnostics"].clone()
    };
    let both = previewed();
    assert!(both["system"].is_object(), "no system info in {both}");
    assert!(both["settings"].is_object(), "no settings in {both}");
    assert!(
        both["system"]["app"]
            .as_str()
            .is_some_and(|app| app.starts_with("Ardia ")),
        "{both}"
    );
    assert_eq!(both["system"]["arch"], std::env::consts::ARCH);
    assert_eq!(both["system"]["windows"], 1);
    assert_eq!(both["system"]["private_windows"], 0);
    assert!(
        both["system"]
            .as_object()
            .is_some_and(|system| system.values().all(|value| !value.is_null())),
        "a value this system can't read was guessed in {both}"
    );
    assert_eq!(both["settings"]["setting_tabLayout"], "sidebar");
    for (key, on, system, settings) in [
        (AttachmentKey::System, false, false, true),
        (AttachmentKey::Settings, false, false, false),
        (AttachmentKey::System, true, true, false),
    ] {
        hub.command(ReportCommand::SetAttach { key, on });
        let shown = previewed();
        assert_eq!(shown.get("system").is_some(), system, "{shown}");
        assert_eq!(shown.get("settings").is_some(), settings, "{shown}");
    }
}
