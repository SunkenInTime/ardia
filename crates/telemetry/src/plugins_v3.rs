use std::time::Duration;

use crate::counts;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Event {
    Discovered,
    Enabled,
    Disabled,
    Reloaded,
    ShutDown,
    AwaitingReview,
    GrantChanged,
    ProcessSpawned,
    ProcessTreeKilled,
    WorkerStarted,
    CdpSessionOpened,
    ShortcutRegistered,
    SlotRegistered,
    DockPanelRegistered,
    TabEventsSent,
}

impl Event {
    pub const fn field(self) -> &'static str {
        match self {
            Event::Discovered => "plugin_v3_discovered",
            Event::Enabled => "plugin_v3_enabled",
            Event::Disabled => "plugin_v3_disabled",
            Event::Reloaded => "plugin_v3_reloaded",
            Event::ShutDown => "plugin_v3_shut_down",
            Event::AwaitingReview => "plugin_v3_awaiting_review",
            Event::GrantChanged => "plugin_v3_grants_changed",
            Event::ProcessSpawned => "plugin_v3_processes_spawned",
            Event::ProcessTreeKilled => "plugin_v3_process_trees_killed",
            Event::WorkerStarted => "plugin_v3_workers_started",
            Event::CdpSessionOpened => "plugin_v3_cdp_sessions_opened",
            Event::ShortcutRegistered => "plugin_v3_shortcuts_registered",
            Event::SlotRegistered => "plugin_v3_slots_registered",
            Event::DockPanelRegistered => "plugin_v3_dock_panels_registered",
            Event::TabEventsSent => "plugin_v3_tab_events_sent",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Failure {
    Manifest,
    Entrypoint,
    Runtime,
    Grant,
    Process,
    Teardown,
    Refused,
}

impl Failure {
    pub const fn field(self) -> &'static str {
        match self {
            Failure::Manifest => "plugin_v3_errors_manifest",
            Failure::Entrypoint => "plugin_v3_errors_entrypoint",
            Failure::Runtime => "plugin_v3_errors_runtime",
            Failure::Grant => "plugin_v3_errors_grant",
            Failure::Process => "plugin_v3_errors_process",
            Failure::Teardown => "plugin_v3_errors_teardown",
            Failure::Refused => "plugin_v3_errors_refused",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Timing {
    Discovery,
    Enable,
    Teardown,
}

impl Timing {
    pub const fn field(self) -> &'static str {
        match self {
            Timing::Discovery => "plugin_v3_discovery_ms",
            Timing::Enable => "plugin_v3_enable_ms",
            Timing::Teardown => "plugin_v3_teardown_ms",
        }
    }
}

pub fn note(event: Event) {
    counts::count(event.field());
}

pub fn note_many(event: Event, by: u64) {
    counts::add(event.field(), by);
}

pub fn failed(failure: Failure) {
    counts::count(failure.field());
}

pub fn took(timing: Timing, elapsed: Duration) {
    counts::add(
        timing.field(),
        elapsed.as_millis().min(u128::from(u32::MAX)) as u64,
    );
    counts::raise(
        match timing {
            Timing::Discovery => "plugin_v3_discovery_ms_max",
            Timing::Enable => "plugin_v3_enable_ms_max",
            Timing::Teardown => "plugin_v3_teardown_ms_max",
        },
        elapsed.as_millis().min(u128::from(u32::MAX)) as u64,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_field_is_a_static_snake_case_name_with_no_free_text() {
        let fields = [
            Event::Discovered.field(),
            Event::TabEventsSent.field(),
            Failure::Manifest.field(),
            Failure::Refused.field(),
            Timing::Enable.field(),
        ];
        for field in fields {
            assert!(field.starts_with("plugin_v3_"), "{field}");
            assert!(
                field
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
                "{field}"
            );
        }
    }
}
