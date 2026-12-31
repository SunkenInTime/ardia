use std::collections::HashMap;
use std::sync::{Arc, Weak};
use std::time::Duration;

use serde_json::Value;
use telemetry::Consent;

use crate::control_scope::{ControlScope, PerScope};
use crate::coordinator::AppCoordinator;
use crate::ipc::ControlError;

pub const FIRST_READ: Duration = Duration::from_secs(3);
pub const READ_EVERY: Duration = Duration::from_secs(10 * 60);
pub const STATUS_CALL: &str = "ac_cli_control";

type Fields = &'static [(&'static str, &'static str)];

const WINDOWLESS_PAGES: Fields = &[
    ("given", "windowless_pages_given_geometry"),
    ("missed", "windowless_pages_missing_geometry"),
];

const TOKEN_COMMANDS: Fields = &[
    ("accessibility", "cli_cdp_commands_accessibility"),
    ("ardia", "cli_cdp_commands_ardia"),
    ("browser", "cli_cdp_commands_browser"),
    ("dom", "cli_cdp_commands_dom"),
    ("emulation", "cli_cdp_commands_emulation"),
    ("fetch", "cli_cdp_commands_fetch"),
    ("input", "cli_cdp_commands_input"),
    ("network", "cli_cdp_commands_network"),
    ("page", "cli_cdp_commands_page"),
    ("runtime", "cli_cdp_commands_runtime"),
    ("storage", "cli_cdp_commands_storage"),
    ("target", "cli_cdp_commands_target"),
    ("other", "cli_cdp_commands_other"),
    ("refused", "cli_cdp_commands_refused"),
    ("closed", "cli_cdp_sessions_closed"),
];

const PAGE_SIGNALS: Fields = &[
    ("consoleReads", "cli_page_signal_console_reads"),
    ("networkReads", "cli_page_signal_network_reads"),
    ("pageDeltaReads", "cli_page_signal_page_delta_reads"),
    ("focusedOrigins", "cli_page_signal_focused_origins"),
    ("originMismatches", "cli_page_signal_origin_mismatches"),
    ("hitTests", "cli_page_signal_hit_tests"),
    ("hitTestsFailed", "cli_page_signal_hit_tests_failed"),
    ("hitTestsCancelled", "cli_page_signal_hit_tests_cancelled"),
    ("remoteFrames", "cli_page_signal_remote_frames"),
    ("occluded", "cli_page_signal_occluded"),
];

const NETWORK_RING: Fields = &[
    ("captured", "cli_network_ring_captured"),
    ("evicted", "cli_network_ring_evicted"),
    ("reads", "cli_network_ring_reads"),
    ("rings", "cli_network_ring_rings"),
    ("slow", "cli_network_ring_slow"),
    ("failed", "cli_network_ring_failed"),
];

const ENGINE_CLI: Fields = &[
    ("sessionsOpened", "cli_engine_sessions_opened"),
    ("sessionsRefused", "cli_engine_sessions_refused"),
    ("sessionCommands", "cli_engine_session_commands"),
    ("sessionEvents", "cli_engine_session_events"),
    ("sessionEventsCut", "cli_engine_session_events_cut"),
    ("snapshots", "cli_engine_snapshots"),
    ("snapshotsFailed", "cli_engine_snapshots_failed"),
    ("snapshotRefs", "cli_engine_snapshot_refs"),
    ("snapshotsModal", "cli_engine_snapshots_modal"),
    ("occludedRefs", "cli_engine_occluded_refs"),
    ("settles", "cli_engine_settles"),
    ("settlesTimedOut", "cli_engine_settles_timed_out"),
    ("settleMs", "cli_engine_settle_ms"),
    ("hitTests", "cli_engine_hit_tests"),
    ("clicks", "cli_engine_clicks"),
    ("clicksBlocked", "cli_engine_clicks_blocked"),
    ("dismissFound", "cli_engine_dismiss_found"),
    ("refsRebound", "cli_engine_refs_rebound"),
    ("refsStale", "cli_engine_refs_stale"),
    ("screenshots", "cli_engine_screenshots"),
    ("screenshotsHidden", "cli_engine_screenshots_hidden"),
    ("screenshotsFailed", "cli_engine_screenshots_failed"),
    ("screenshotsDownscaled", "cli_engine_screenshots_downscaled"),
    ("screenshotsInstant", "cli_engine_screenshots_instant"),
    (
        "screenshotsInstantFallbacks",
        "cli_engine_screenshots_instant_fallbacks",
    ),
    ("cancelled", "cli_engine_cancelled"),
    ("clicksUnverified", "cli_engine_clicks_unverified"),
    ("refused", "cli_engine_refused"),
    ("probesReused", "cli_engine_probes_reused"),
    ("probesMissed", "cli_engine_probes_missed"),
    ("quickRechecks", "cli_engine_quick_rechecks"),
    (
        "quickRecheckFallbacks",
        "cli_engine_quick_recheck_fallbacks",
    ),
    ("pageDeltas", "cli_engine_page_deltas"),
    ("pageDeltasUnchanged", "cli_engine_page_deltas_unchanged"),
    (
        "pageDeltasFullFallback",
        "cli_engine_page_deltas_full_fallback",
    ),
    ("screenshotsSom", "cli_engine_screenshots_som"),
    ("screenshotsUnchanged", "cli_engine_screenshots_unchanged"),
    ("screenshotsRefCrop", "cli_engine_screenshots_ref_crop"),
    ("acts", "cli_engine_acts"),
    ("actsFailed", "cli_engine_acts_failed"),
    ("actsNotDelivered", "cli_engine_acts_not_delivered"),
];

const GROUPS: [(&str, Fields); 5] = [
    ("windowlessPages", WINDOWLESS_PAGES),
    ("tokenCommands", TOKEN_COMMANDS),
    ("pageSignals", PAGE_SIGNALS),
    ("networkRing", NETWORK_RING),
    ("engineCli", ENGINE_CLI),
];

#[derive(Default)]
struct Seen {
    coordinator: Weak<AppCoordinator>,
    period: Option<Consent>,
    totals: HashMap<&'static str, u64>,
    stale: [bool; GROUPS.len()],
}

static SEEN: PerScope<Seen> = PerScope::new();

pub fn start(coordinator: &Arc<AppCoordinator>) {
    watch(coordinator);
    if let Some(client) = telemetry::client() {
        let scope = ControlScope::current();
        client.every(FIRST_READ, Some(READ_EVERY), move || scope.run(read_now));
    }
}

pub(crate) fn watch(coordinator: &Arc<AppCoordinator>) {
    let coordinator = Arc::downgrade(coordinator);
    SEEN.with(|seen| {
        if !seen.coordinator.ptr_eq(&coordinator) {
            *seen = Seen {
                coordinator,
                period: crate::counted::token(),
                ..Seen::default()
            };
        }
    });
}

pub fn read_now() {
    let Some(consent) = crate::counted::token() else {
        return;
    };
    let Some(coordinator) = SEEN.with(|seen| seen.coordinator.upgrade()) else {
        return;
    };
    let scope = ControlScope::current();
    let owner = Arc::downgrade(&coordinator);
    coordinator.post(move |coordinator| {
        let Some(engine) = coordinator.engine().filter(|engine| engine.is_started()) else {
            return;
        };
        let reply = engine.call_service(STATUS_CALL, "", "{}");
        coordinator.spawn(async move {
            if let Ok(status) = reply.await {
                scope.run(|| {
                    SEEN.with(|seen| {
                        if seen.coordinator.ptr_eq(&owner) {
                            note_status(seen, &status, Some(&consent));
                        }
                    })
                });
            }
        });
    });
}

fn whole(value: Option<&Value>) -> u64 {
    value
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite() && *n > 0.0)
        .map_or(0, |n| n as u64)
}

fn note_status(seen: &mut Seen, status: &Value, consent: Option<&Consent>) {
    if !telemetry::still_valid(consent) {
        return;
    }
    if seen.period.as_ref() != consent {
        seen.period = consent.cloned();
        seen.stale = [true; GROUPS.len()];
    }
    for (group, (key, fields)) in GROUPS.iter().enumerate() {
        let Some(totals) = status.get(*key).filter(|totals| totals.is_object()) else {
            continue;
        };
        let fresh = !seen.stale[group];
        seen.stale[group] = false;
        for &(name, field) in fields.iter() {
            let total = whole(totals.get(name));
            let before = seen.totals.entry(field).or_default();
            let delta = if fresh {
                total.saturating_sub(*before)
            } else {
                0
            };
            *before = (*before).max(total);
            telemetry::counts::add_for(consent, field, delta);
        }
    }
}

pub fn devtools_endpoint_field(answer: &Result<Value, ControlError>) -> Option<&'static str> {
    let Err(problem) = answer else {
        return Some("cli_socket_devtools_endpoint_given");
    };
    match problem.message.as_str() {
        crate::control_protocol::CONTROL_OFF => Some("cli_socket_devtools_endpoint_control_off"),
        crate::control_methods::LEFT | crate::ipc::LEFT_BEFORE_ANSWER => {
            Some("cli_socket_devtools_endpoint_left")
        }
        crate::control_methods::SERVER_OFF => Some("cli_socket_devtools_endpoint_server_off"),
        crate::control_methods::UNREADABLE => Some("cli_socket_devtools_endpoint_unreadable"),
        crate::control_methods::STALE => Some("cli_socket_devtools_endpoint_stale"),
        _ => None,
    }
}

pub fn note_devtools_endpoint(consent: Option<&Consent>, answer: &Result<Value, ControlError>) {
    if let Some(field) = devtools_endpoint_field(answer) {
        telemetry::counts::add_for(consent, field, 1);
    }
}

#[cfg(test)]
#[path = "engine_cli_counts_tests.rs"]
mod tests;
