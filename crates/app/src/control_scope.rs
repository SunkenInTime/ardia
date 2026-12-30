pub use state::control_scope::*;

#[cfg(test)]
mod scan;

#[cfg(test)]
mod tests {
    use super::scan::{process_wide_collections, sources};

    const KNOWN_PROCESS_WIDE: &[&str] = &[
        "app_icon_choice/macos.rs DOCK_DRAWS",
        "app_icon_choice/macos.rs LAUNCH_ICON",
        "app_icon_choice/macos/bundle.rs helper_writers::WRITERS",
        "app_icon_choice/mod.rs PREVIEWS",
        "app_icon_choice/platform.rs PREPARED",
        "app_icon_choice/tests.rs RESTYLED",
        "app_icon_choice/tests.rs a_cold_picker_renders_placeholders_and_every_preview_arrives_from_a_worker::COLD",
        "app_icon_choice/tests.rs a_default_preview_cannot_land_after_a_restyle_that_raced_its_store::RACED",
        "app_icon_choice/tests.rs a_preview_that_crashes_holds_up_no_other_and_never_asks_in_a_loop::CRASHES",
        "app_icons/mod.rs PATHS",
        "automation_rules.rs SLOTS",
        "automations.rs APP_LINKS",
        "bookmark_engine.rs READ",
        "calendar.rs HUB",
        "child_cpu/macos.rs known::KNOWN",
        "child_cpu/macos.rs known_gpu::KNOWN_GPU",
        "config_problems.rs CURRENT",
        "config_theme.rs CURRENT",
        "control_events/regressions.rs NEXT",
        "control_ops/air_traffic.rs new_rule_id::COUNTER",
        "control_ops/logpoints.rs NEXT_ID",
        "control_ops/logpoints.rs RETAINED_MAP_BYTES",
        "control_peer/linux.rs RUNNER_SCANS",
        "control_peer/macos.rs NULL_RELEASES",
        "control_peer/tests/linux.rs a_runner_scan_that_hangs_runs_out_of_time_and_leaves_the_peer_unkeyed::SCANS",
        "control_signals.rs APP_ACTIVE",
        "control_signals.rs ASLEEP",
        "control_signals.rs IDLE",
        "control_workspace.rs LAST_USAGE_READ",
        "download_hooks.rs HOOKS",
        "drag_sessions/macos.rs GUARDED",
        "engine_cli_counts.rs COORDINATOR",
        "engine_cli_counts.rs SEEN",
        "extensions.rs EXTENSIONS_KNOWN",
        "extensions.rs EXTENSIONS_LOAD_REPORTED",
        "extensions.rs with_load_health::BOOKS",
        "extensions/staging/mod.rs STAGED_THIS_RUN",
        "import.rs FOLDER_SAVES",
        "ipc/unix/connection.rs serve::CONNECTIONS",
        "ipc/unix/folder.rs bind_privately::STAGED",
        "launch_journey.rs JOURNEY",
        "library_actions.rs DOWNLOAD_FLOWS",
        "link_sources.rs SENDERS",
        "linux_update_kind.rs RELAUNCH",
        "live/mod.rs HUB",
        "meadow/mod.rs EVENTS",
        "mouse_gestures.rs coordinator::COORDINATOR",
        "mouse_shortcuts/mod.rs coordinator::COORDINATOR",
        "ntp_extras.rs STORE",
        "os_secrets/secret_service.rs RETIRED_SERVICES",
        "page_icons.rs page_icon_worker::WORKER",
        "page_swipe/mod.rs coordinator::COORDINATOR",
        "page_swipe/mod.rs swipes::SWIPES",
        "plugins/after_update.rs RUNS",
        "plugins/official.rs VERIFIED_STAMPS",
        "plugins/official/tree.rs TREE_HASHES",
        "plugins/v3/official.rs GATES",
        "power_up/mod.rs PLAYER",
        "race_lab/off_main.rs DRAWN_PATHS",
        "race_lab/off_main.rs MOVED",
        "report.rs HUB",
        "screen_capture/mod.rs CACHE",
        "screen_capture/patience.rs DRAWS",
        "scripting/mac.rs coordinator_cell::COORDINATOR",
        "scroll_zoom.rs coordinator::COORDINATOR",
        "scroll_zoom.rs wheel::WHEEL",
        "shutdown_watchdog.rs QUIT",
        "state/control_scope.rs NEXT_SCOPE",
        "symbols/mod.rs cache::CACHE",
        "system_probe/mod.rs DEFAULT_BROWSER",
        "system_probe/mod.rs LOGIN_ITEM",
        "system_probe/tests.rs COLD_CACHE",
        "system_probe/tests.rs FIRST_CACHE",
        "system_probe/tests.rs LANDED_CACHE",
        "system_probe/tests.rs PREWARM_CACHE",
        "system_probe/tests.rs RACE_CACHE",
        "system_probe/tests.rs REPROBE_CACHE",
        "system_probe/tests.rs REPROBE_RACE_CACHE",
        "system_probe/tests.rs STALE_CACHE",
        "system_probe/tests.rs WARM_CACHE",
        "system_probe/tests.rs a_probe_that_crashed_drops_its_waiters_and_lets_the_next_one_answer::CRASHED",
        "system_probe/tests.rs a_recheck_keeps_the_visible_browser_choice_until_the_result_arrives::CACHE",
        "system_state/mod.rs WATCH_HUB",
        "telemetry/mod.rs WATCH_FOLLOWER",
        "telemetry_events.rs COORDINATOR",
        "telemetry_events.rs HANGS",
        "telemetry_events.rs TOOLBAR_SHOWN",
        "telemetry_snapshot.rs LATEST",
        "update_prewarm.rs PREWARMER",
        "webkit-crate/certs.rs transport_writes::WRITES",
        "webkit-crate/downloads/macos.rs TICK_QUEUED",
        "webkit-crate/notification_hub.rs a_post_closed_while_macos_asks_is_never_shown::WAITING",
        "webkit-crate/notification_hub.rs a_withdraw_waits_until_the_released_post_is_submitted::WAITING",
        "webkit-crate/notification_hub.rs cancelling_one_queued_post_keeps_its_replacement::WAITING",
        "webkit-crate/notification_hub/macos.rs PENDING",
        "webkit-crate/notification_hub/macos.rs WAITING",
        "webkit-crate/page/macos/commands.rs pictures::PICTURES",
        "webkit-crate/page_events.rs securities::MAP",
        "webkit-crate/page_safety.rs HISTORY_HOOKS",
        "webkit-crate/page_safety.rs history_queue::QUEUE",
        "webkit-crate/page_safety.rs history_writes::WRITES",
        "webkit-crate/page_safety.rs main_jobs::JOBS",
        "webkit-crate/retiring.rs RETIRED",
        "webkit-crate/site_answers.rs BOOK",
        "webkit-crate/site_data.rs BOOK",
        "webkit-crate/site_settings.rs BOOK",
        "webkit-crate/telemetry.rs TALLY",
        "webkit/autofill.rs BOOK",
        "webkit/logins.rs BOOK",
        "webkit/media.rs BOOK",
        "webkit/notifications.rs BOOK",
        "webkit/notifications.rs COORDINATOR",
        "webkit/site_data.rs BOOK",
        "webkit/site_sync.rs SYNC",
        "webkit/swap.rs SWAPS",
        "webui_pages.rs SAMPLER",
        "window_roles/macos.rs HOOKED",
    ];

    #[test]
    fn statics_follow_fields_and_imports_in_their_own_module() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app/src");
        std::fs::create_dir_all(root.join("webkit")).unwrap();
        std::fs::create_dir_all(dir.path().join("webkit/src")).unwrap();
        std::fs::write(
            root.join("records.rs"),
            r"
            pub struct State { rows: BTreeMap<u32, u32> }
            pub struct Empty;
        ",
        )
        .unwrap();
        std::fs::write(
            root.join("control_test.rs"),
            r#"
            use crate::records::{State as Shared, Empty};
            struct State { local: PerScope<Vec<u8>> }
            struct Wrapper<T>(
                T,
                [u8; 4],
                Shared,
            );
            type First = Wrapper<u8>;
            type Second = First;
            struct Outer { nested: Option<Second>, next: Option<Box<Outer>> }
            ::std::thread_local! { static THREAD: Vec<u8> = vec![]; static TEXT: &str = "{"; }
            static SCOPED: Mutex<State> = init();
            static CLEAN: Mutex<Empty> = init();
            static SHARED: Mutex<
                Option<Outer>
            > = init();
            mod counter {
                struct State { count: AtomicU64 }
                static COUNT: Option<State> = None;
            }
            mod other {
                struct State { count: u64 }
                static CLEAN: Option<State> = None;
            }
        "#,
        )
        .unwrap();
        let book = "struct Ledger { ids: BTreeSet<u32> } static BOOK: Mutex<Ledger> = init();";
        std::fs::write(root.join("webkit/site.rs"), book).unwrap();
        std::fs::write(dir.path().join("webkit/src/site.rs"), book).unwrap();
        assert_eq!(
            process_wide_collections(&root),
            [
                "control_test.rs COUNT",
                "control_test.rs SHARED",
                "webkit-crate/site.rs BOOK",
                "webkit/site.rs BOOK"
            ]
        );
    }

    #[test]
    fn only_the_scoped_or_write_once_payload_is_exempt() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app/src");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("cache.rs"),
            r"
            use std::sync::OnceLock as Once;
            struct Nested { cells: Vec<Once<u32>> }
            struct Mixed { scoped: PerScope<Vec<u8>>, shared: VecDeque<u32> }
            struct Listener { handler: Arc<dyn Fn(Vec<u8>)> }
            static FIXED: Once<Vec<u8>> = init();
            static CALLBACK: Mutex<Listener> = init();
            static NESTED: Once<Nested> = init();
            static mut REPLACEABLE: Once<Vec<u8>> = init();
            static BOTH: LazyLock<Mutex<Mixed>> = init();
            fn one() {
                struct State { ids: HashSet<String> }
                static LOCAL: Option<State> = None;
            }
            fn two() {
                struct State { ids: u32 }
                static LOCAL: Option<State> = None;
            }
            ",
        )
        .unwrap();
        assert_eq!(
            process_wide_collections(&root),
            [
                "cache.rs BOTH",
                "cache.rs NESTED",
                "cache.rs REPLACEABLE",
                "cache.rs one::LOCAL",
            ]
        );
    }

    #[test]
    fn process_wide_state_is_per_scope_or_belongs_to_the_coordinator() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let found = process_wide_collections(&root);
        assert!(
            found.is_sorted_by(|a, b| a < b),
            "duplicate static labels: {found:?}"
        );
        let added: Vec<&String> = found
            .iter()
            .filter(|f| !KNOWN_PROCESS_WIDE.contains(&f.as_str()))
            .collect();
        assert!(
            added.is_empty(),
            "process-wide state is shared by every test in the binary, so parallel tests see each other's entries: {added:?}. Keep per-coordinator state in coordinator::Bridge and control state in control_scope::PerScope"
        );
        let gone: Vec<&&str> = KNOWN_PROCESS_WIDE
            .iter()
            .filter(|known| !found.iter().any(|f| f == *known))
            .collect();
        assert!(
            gone.is_empty(),
            "these are no longer process-wide, so take them off KNOWN_PROCESS_WIDE: {gone:?}"
        );
    }

    #[test]
    fn every_integration_test_that_serves_the_socket_enters_its_own_scope() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
        let mut files = Vec::new();
        sources(&root, &mut files);
        let mut unscoped: Vec<String> = files
            .iter()
            .filter(|file| {
                std::fs::read_to_string(file).is_ok_and(|text| {
                    text.contains("ControlServer::start")
                        && !text.contains("ControlScope::isolated()")
                })
            })
            .map(|file| file.display().to_string())
            .collect();
        unscoped.sort();
        assert!(
            unscoped.is_empty(),
            "a test that starts a ControlServer in the process-wide scope shares its sessions, event queues and teardown with every other such test in the binary: {unscoped:?}. Enter ControlScope::isolated() before building the coordinator and keep the guard until the server drops"
        );
    }

    #[test]
    fn every_test_that_answers_a_hook_question_holds_the_coordinator_clock() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        sources(&root, &mut files);
        let dispatcher = root.join("ipc.rs");
        let mut unheld: Vec<String> = files
            .iter()
            .filter(|file| **file != dispatcher)
            .filter(|file| {
                std::fs::read_to_string(file).is_ok_and(|text| {
                    text.contains("control_decide::answer(") && !text.contains("set_clock(")
                })
            })
            .map(|file| file.strip_prefix(&root).unwrap().display().to_string())
            .collect();
        unheld.sort();
        assert!(
            unheld.is_empty(),
            "these tests answer hook questions on the real clock, so a runner stall past the 250 ms decide deadline settles the question before the answer lands: {unheld:?}. Hold the coordinator clock with AppCoordinator::set_clock before the question is asked"
        );
    }
}
