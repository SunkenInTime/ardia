use std::path::Path;
use std::sync::Arc;

use parking_lot::Mutex;
use serde_json::{Map, Value, json};
use state::store::{BrowserStore, Interest, Subscription};
use state::{BrowserState, Topics};
use telemetry::{AppInfo, Config, Poster, SharingSource, counts};

use crate::net::Transport;

pub use crate::platform::telemetry::{boot_time_ms, memory_gb, model, os_version};
use crate::platform::telemetry::{recorded_engine_match, share_native_consent};

pub struct SharedNetPoster;

impl Poster for SharedNetPoster {
    fn post(&self, url: &str, headers: &[(&str, &str)], body: &[u8]) -> u16 {
        crate::net::shared().map_or(0, |net| post_with(net.as_ref(), url, headers, body))
    }
}

fn post_with(net: &dyn Transport, url: &str, headers: &[(&str, &str)], body: &[u8]) -> u16 {
    let headers: Vec<(&str, String)> = headers
        .iter()
        .map(|(name, value)| (*name, (*value).to_owned()))
        .collect();
    net.send("POST", url, &headers, Some(body.to_vec()))
        .map_or(0, |reply| reply.status)
}

fn warm_off_main() {
    let _ = std::thread::Builder::new()
        .name("ardia-net-warm".into())
        .spawn(|| {
            ::platform::scheduling::ThreadRole::Utility.apply();
            crate::net::shared();
        });
    let _ = std::thread::Builder::new()
        .name("ardia-telemetry-warm".into())
        .spawn(|| {
            ::platform::scheduling::ThreadRole::Utility.apply();
            telemetry::sanitize::clean_properties(&Map::from_iter([(
                "warm".to_owned(),
                json!("warm"),
            )]));
        });
}

pub const ENGINE_MATCHES: [&str; 4] = ["exact", "nearest", "local", "unknown"];
pub const ENGINE_MATCH_KEY: &str = "ArdiaEngineMatch";

pub fn engine_match(recorded: Option<&str>) -> Option<&'static str> {
    ENGINE_MATCHES
        .into_iter()
        .find(|known| Some(*known) == recorded)
}

pub fn launch_props(recorded_engine_match: Option<&str>) -> Map<String, Value> {
    let mut props = Map::new();
    props.insert("memory_gb".into(), json!(memory_gb()));
    if let Some(matched) = engine_match(recorded_engine_match) {
        props.insert("engine_match".into(), json!(matched));
    }
    props
}

pub fn app_info(scratch: bool) -> AppInfo {
    AppInfo {
        app_version: crate::cli::current_app_version(),
        app_build: Some("gpui".to_owned()),
        os_version: os_version(),
        dev: cfg!(debug_assertions),
        isolated: scratch,
        engine_version: None,
        process_start: Some(telemetry::ids::now_ms()),
        boot_time: boot_time_ms(),
        ..AppInfo::default()
    }
}

pub(crate) fn existing_install_for_daily(data_dir: &Path, has_saved_session: bool) -> bool {
    has_saved_session || crate::onboarding_doc::read(data_dir).is_some_and(|o| o.completed)
}

pub fn start(data_dir: &Path, scratch: bool, has_saved_session: bool) {
    let info = app_info(scratch);
    let url = telemetry::test_endpoint(
        scratch,
        std::env::var(telemetry::TEST_ENDPOINT_ENV).ok().as_deref(),
    );
    let poster = Some(Arc::new(SharedNetPoster) as Arc<dyn Poster>);
    counts::register_source(webkit_counts);
    counts::register_source(|_| {
        let taken = crate::theme_preset_counts::take();
        Map::from_iter([
            (
                "theme_presets_edited".to_owned(),
                json!(taken.theme_presets_edited),
            ),
            (
                "theme_presets_reset".to_owned(),
                json!(taken.theme_presets_reset),
            ),
        ])
    });
    engine::desktop::count_rejected_host_input_with(|| {
        counts::count("engine_host_input_rejected");
    });
    engine::desktop::count_unsupported_ops_with(|| {
        counts::count("engine_unsupported_ops");
    });
    telemetry::consent::on_period_change(|| {
        share_native_consent();
        profile::notify_consent_change();
    });
    warm_off_main();
    let mut launch_props = launch_props(recorded_engine_match().as_deref());
    launch_props.extend(crate::native_messaging_probe::launch_props());
    telemetry::start_probing_launch(
        Config {
            data_dir: data_dir.to_path_buf(),
            info,
            url,
            poster,
            continuing: false,
            launch_props,
        },
        Box::new(crate::telemetry_events::hardware_props_after_first_window),
    );
    profile::set_freeze_details(
        crate::cli::current_app_version(),
        crate::telemetry_events::freeze_context,
    );
    share_native_consent();
    telemetry::crash::install_panic_hook();
    if let Some(client) = telemetry::client() {
        let existing = existing_install_for_daily(data_dir, has_saved_session);
        let channel = crate::updater::channel_for_reports();
        telemetry::daily::start_daily(client.clone(), existing, channel);
        client.every(
            telemetry::HOUR,
            Some(telemetry::HOUR),
            crate::telemetry_snapshot::hourly,
        );
    }
}

fn webkit_counts(consent: Option<&telemetry::Consent>) -> Map<String, Value> {
    crate::webkit::telemetry::take_for(consent)
}

pub fn started(coordinator: &Arc<crate::coordinator::AppCoordinator>) {
    let unclean = telemetry::client()
        .and_then(|client| client.session_start())
        .is_some_and(|session| session.previous == telemetry::PreviousSession::Unclean);
    crate::telemetry_events::start(coordinator, unclean);
    crate::engine_cli_counts::start(coordinator);
    state::telemetry_hooks::release_top_apps_sharing(capture_top_apps_sharing);
    show_watch_notice_when_a_window_is_open(coordinator.store());
    follow_watch_changes(coordinator);
}

static WATCH_FOLLOWER: Mutex<Option<std::sync::Weak<crate::coordinator::AppCoordinator>>> =
    Mutex::new(None);

fn follow_watch_changes(coordinator: &Arc<crate::coordinator::AppCoordinator>) {
    static LISTENING: std::sync::Once = std::sync::Once::new();
    *WATCH_FOLLOWER.lock() = Some(Arc::downgrade(coordinator));
    LISTENING.call_once(|| {
        telemetry::client::on_watch_change(|| {
            let Some(coordinator) = WATCH_FOLLOWER
                .lock()
                .as_ref()
                .and_then(|weak| weak.upgrade())
            else {
                return;
            };
            coordinator.post(|coordinator| {
                coordinator.refresh_settings_values(vec![
                    ui::settings::data::SettingsQuery::SavedInstallId,
                ]);
                show_watch_notice(coordinator.store());
            });
        });
    });
}

pub const WATCH_ENDED_TITLE: &str = "Sharing is off again";
static WATCH_NOTICE: Mutex<Option<Subscription>> = Mutex::new(None);

pub fn watch_ended_message(report: &str) -> String {
    format!("The 14 days you shared for {report} are over. Thanks for helping fix it.")
}

fn show_watch_notice_when_a_window_is_open(store: &Arc<BrowserStore>) {
    show_watch_notice(store);
    let watched = Arc::downgrade(store);
    let subscription = store.subscribe(
        Interest::Topics(Topics::FOCUS | Topics::WINDOWS),
        move |_| {
            if let Some(store) = watched.upgrade() {
                show_watch_notice(&store);
            }
        },
    );
    *WATCH_NOTICE.lock() = Some(subscription);
}

fn show_watch_notice(store: &BrowserStore) -> bool {
    static SHOWING: Mutex<()> = Mutex::new(());
    let _showing = SHOWING.lock();
    let Some(client) = telemetry::client() else {
        return false;
    };
    let Some(report) = client.saved_text("watchEndedNotice") else {
        return false;
    };
    let Some(window) = crate::menu_bridge::focused_window(&store.snapshot()) else {
        return false;
    };
    let now = state::store::now_ms();
    let toast = state::windows::Toast {
        id: ui::popovers::toast::next_toast_id(),
        kind: state::windows::ToastKind::Info,
        message: format!("{WATCH_ENDED_TITLE}\n{}", watch_ended_message(&report)),
        action: Some(ui::popovers::toast::open_settings_action("general")),
        icon: Some("checkmark.shield".to_owned()),
        created_at: now,
        expires_at: Some(now + ui::popovers::toast::TOAST_ACTION_MS),
    };
    if store
        .dispatch(state::Action::PushToast { window, toast })
        .is_err()
    {
        return false;
    }
    client.save_fields(Map::from_iter([(
        "watchEndedNotice".to_owned(),
        Value::Null,
    )]));
    true
}

fn capture_top_apps_sharing(
    event: &'static str,
    props: serde_json::Map<String, serde_json::Value>,
) {
    telemetry::capture(event, props);
}

pub fn shown(dir: &Path) -> Option<telemetry::choice::Shown> {
    telemetry::client()
        .filter(|client| client.data_dir() == dir)
        .map(|client| client.shown())
}

pub fn set_sharing(
    dir: &Path,
    on: bool,
    source: SharingSource,
    placement: Option<telemetry::AskPlacement>,
) -> bool {
    match telemetry::client().filter(|client| client.data_dir() == dir) {
        Some(client) => {
            client.set_sharing(on, source, placement);
            true
        }
        None => false,
    }
}

pub fn dismiss_ask(dir: &Path) -> bool {
    match telemetry::client().filter(|client| client.data_dir() == dir) {
        Some(client) => {
            client.dismiss_ask();
            true
        }
        None => false,
    }
}

pub fn replace_install_id(dir: &Path) -> Option<String> {
    telemetry::client()
        .filter(|client| client.data_dir() == dir)
        .map(|client| telemetry::reset_anonymous_id(&client))
}

pub fn session_ending_captures() {
    crate::telemetry_snapshot::session_ending();
    crate::telemetry_events::session_ending();
}

pub fn quit() {
    crate::telemetry_snapshot::session_ending();
    crate::telemetry_events::session_ending();
    telemetry::session_ending();
    telemetry::client::stop();
}

#[derive(Default)]
struct Seen {
    tabs: usize,
    windows: usize,
    full_screens: Vec<(String, bool)>,
    splits: Vec<String>,
}

pub fn watch_store(store: &BrowserStore) -> Subscription {
    let seen = Arc::new(Mutex::new(seen_of(&store.snapshot())));
    store.subscribe(
        Interest::Topics(Topics::TABS | Topics::WINDOWS | Topics::SPLITS),
        move |update| note_update(&mut seen.lock(), &update.state),
    )
}

fn seen_of(state: &BrowserState) -> Seen {
    Seen {
        tabs: state.tabs.len(),
        windows: state.windows.len(),
        full_screens: state
            .windows
            .iter()
            .map(|(id, w)| (id.as_str().to_owned(), w.is_full_screen()))
            .collect(),
        splits: state
            .splits
            .keys()
            .map(|id| id.as_str().to_owned())
            .collect(),
    }
}

fn note_update(seen: &mut Seen, state: &BrowserState) {
    let now = seen_of(state);
    counts::add("tabs_opened", now.tabs.saturating_sub(seen.tabs) as u64);
    counts::add(
        "windows_opened",
        now.windows.saturating_sub(seen.windows) as u64,
    );
    let entered = now
        .full_screens
        .iter()
        .filter(|(id, on)| {
            *on && seen
                .full_screens
                .iter()
                .any(|(was, before)| was == id && !before)
        })
        .count();
    counts::add("full_screens_entered", entered as u64);
    if telemetry::is_sharing() {
        for (id, split) in state.splits.iter() {
            if seen.splits.iter().any(|known| known == id.as_str()) {
                continue;
            }
            let mut props = Map::new();
            props.insert("panes".into(), json!(split.tab_ids().len()));
            props.insert(
                "orientation".into(),
                serde_json::to_value(split.orientation).unwrap_or(Value::Null),
            );
            telemetry::capture("split_view_opened", props);
        }
    }
    *seen = now;
}

#[cfg(test)]
pub(crate) mod test_client;

#[cfg(test)]
mod existing_install_tests {
    use super::existing_install_for_daily;

    #[test]
    fn saved_session_without_onboarding_doc_counts_as_existing_install() {
        let dir = tempfile::tempdir().expect("dir");
        assert!(!existing_install_for_daily(dir.path(), false));
        assert!(existing_install_for_daily(dir.path(), true));
        crate::onboarding_doc::mark_completed_for_existing_session(dir.path());
        assert!(existing_install_for_daily(dir.path(), false));
    }
}
