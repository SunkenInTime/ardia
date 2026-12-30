use serde_json::Value;
use state::ProfileId;
use state::sync_engine::scope::{ExtractContext, ScopeState};

use super::{FOLDED_GROUPS, PIN_TAB, open_tabs, pin_sync, told_pages};
use crate::adapters::CycleContext;

pub(super) fn read_from(
    cx: &CycleContext,
    profile: &ProfileId,
    state: &ScopeState,
) -> Option<String> {
    let revision = cx.host.store_revision();
    cx.view.profile_view(profile)?;
    if cx.view.state_token() != revision {
        return None;
    }
    if !open_tabs::closes(cx, profile).is_empty() {
        return None;
    }
    let mode = open_tabs::mode(cx, profile);
    let flag = open_tabs::flag(cx, profile);
    let folds = state.other.get(FOLDED_GROUPS);
    let memory = cx.memory.lock().changes();
    Some(format!(
        "{profile:?} {revision} {memory} {mode:?} {flag:?} {folds:?}"
    ))
}

fn waits_for_a_move(cx: &CycleContext, profile: &ProfileId, now: i64) -> bool {
    let until = |entry: &Value| entry.get("w").and_then(Value::as_f64);
    pin_sync(&cx.view.state(), profile)
        .values()
        .filter_map(until)
        .any(|at| now < at as i64)
}

pub(super) fn settles_from(
    cx: &CycleContext,
    profile: &ProfileId,
    prefix: &str,
    extract: &ExtractContext,
) -> Option<String> {
    let moves = prefix == PIN_TAB && waits_for_a_move(cx, profile, extract.now);
    if moves || told_pages::a_page_waits(cx, profile, prefix) {
        return None;
    }
    read_from(cx, profile, extract.state())
}

#[cfg(test)]
#[path = "settled_tests.rs"]
mod tests;
