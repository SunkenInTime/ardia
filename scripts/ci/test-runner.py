import argparse
import bisect
from collections import Counter
import concurrent.futures
from concurrent.futures import CancelledError, ThreadPoolExecutor
from contextlib import contextmanager, nullcontext, suppress
import faulthandler
import filecmp
import json
import os
from pathlib import Path
import queue
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
try:
    import tomllib
except ImportError:
    tomllib = None
import xml.etree.ElementTree as ET


def timeout_seconds(variable, default, maximum=1200):
    value = os.environ.get(variable) or str(default)
    if not value.isdecimal() or not 1 <= int(value) <= maximum:
        raise SystemExit(f"{variable} must be between 1 and {maximum} seconds")
    return int(value)


class Deadline:
    def __init__(self, seconds=None, clock=time.monotonic, elapsed=0):
        self.seconds = seconds
        self.clock = clock
        self.end = None if seconds is None else clock() + seconds - max(0, elapsed)

    def remaining(self, cap):
        if self.end is None:
            return cap
        return max(0, min(cap, self.end - self.clock()))

    def bound(self, timeout, label):
        if self.end is None:
            return timeout
        remaining = self.end - self.clock()
        if remaining <= 0:
            print(f"DEADLINE: the {self.seconds}s test deadline passed before {label} started", flush=True)
            raise subprocess.TimeoutExpired(label, 0)
        return min(timeout, remaining)


def deadline_from_env(variable="GPUI_TESTS_DEADLINE", started_variable="GPUI_TESTS_JOB_STARTED", wall=time.time):
    if not os.environ.get(variable):
        return Deadline()
    seconds = timeout_seconds(variable, 1, maximum=7200)
    started = os.environ.get(started_variable, "")
    if started and not started.isdecimal():
        raise SystemExit(f"{started_variable} must be the job's start time in Unix seconds")
    return Deadline(seconds, elapsed=wall() - int(started) if started else 0)


REPO = Path(__file__).resolve().parents[2]
COMMAND_TIMEOUT = int(os.environ.get("GPUI_TESTS_COMMAND_TIMEOUT") or 2400)
LIBTEST_CHUNK_TIMEOUT = timeout_seconds("GPUI_TESTS_CHUNK_TIMEOUT", 180)
HARNESS_TIMEOUT = timeout_seconds("GPUI_TESTS_HARNESS_TIMEOUT", 600)
SIGNAL_CHECK_SECONDS = 0.2
HEARTBEAT_SECONDS = timeout_seconds("GPUI_TESTS_HEARTBEAT", 60)
NEXTEST_SLOW_SECONDS = 60
NEXTEST_SLOW_PERIODS = 5
TEST_DEADLINE = deadline_from_env()
CLIPPY_BESIDE_BUILD_MIN_CPUS = 6
SUMMARY = re.compile(
    r"^test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored; "
    r"(\d+) measured; (\d+) filtered out;",
    re.MULTILINE,
)
PATH_MOD_DECL = re.compile(
    r'(#\[[^\]]*\]\s*(?:#\[[^\]]*\]\s*)*)(?:pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z0-9_]+)\s*;'
)
TEST_FN = re.compile(
    r'(#\[[^\]]*\]\s*(?:#\[[^\]]*\]\s*)*)(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+([A-Za-z0-9_]+)\s*\('
)
TEST_ATTR = re.compile(r'#\[(?:[\w:]+::)?test\b')
BRACE_TOKEN = re.compile(r'''[{}"']|/[*/]|b?r#*"|b"''')
QUOTE_TOKEN = re.compile(r'''"|'|/[*/]|br#*"|r#*"|b"''')
MACOS_APP_CASES = (
    "applescript_main_thread",
    "hosted_input",
    "native_popover_size",
    "native_windows",
    "password_popover",
    "quit_question_attached",
    "translation_errors",
    "webkit_exit_teardown",
    "webkit_native",
    "webkit_tab_stores",
    "window_layers",
)
MACOS_HARNESSES = {
    "app": ("macos_harnesses",),
    "engine": (
        "appkit_main_thread",
        "framework_load",
    ),
    "ui": ("scale", "shots"),
    "gpui_macos": ("question_keeps_keyboard", "window_zoom"),
}
NON_MACOS_HARNESSES = {
    "app": frozenset({"refusal_dialog_attached"}),
    "app-host": frozenset({"fake_engine"}),
    "test-features": frozenset({"focused_attached_windows"}),
}
LINUX_HARNESSES = (
    ("gpui_platform", "attached_linux"),
    ("app", "refusal_dialog_attached"),
    ("app-host", "fake_engine"),
    ("ui", "shots"),
)
WINDOWS_ATTACHED = ("gpui_platform", "attached_windows")
WINDOWS_HARNESSES = (
    WINDOWS_ATTACHED,
    ("app", "refusal_dialog_attached"),
    ("app-host", "fake_engine"),
)
WINDOWS_FOCUSED_ATTACHED = ("test-features", "focused_attached_windows")
WINDOWS_PLATFORM_HARNESSES = (WINDOWS_ATTACHED,)
MACOS_HEADLESS_HARNESSES = frozenset({
    ("engine", "appkit_main_thread"),
    ("engine", "framework_load"),
    ("ui", "scale"),
    ("ui", "shots"),
    ("gpui_macos", "question_keeps_keyboard"),
    ("gpui_macos", "window_zoom"),
})
MACOS_READS_GPU_PIXELS = (
    "app/integration/platform::toast_icons::",
    "app/app/platform::power_up::",
    "gpui_apple/",
    "gpui_macos/",
)
MACOS_READS_GPU_PIXELS_HARNESSES = frozenset({("ui", "shots")})
MACOS_ENDS_WEBKIT_HARNESSES = frozenset({("app", "webkit_exit_teardown")})
GPU_HANG = "kIOGPUCommandBufferCallbackErrorHang"
GPU_RESET_REPORTS = Path("/Library/Logs/DiagnosticReports")
GPU_RESET_FACTS = ("Date/Time:", "Application:", "Path:")
GPU_RESET_WAIT = 5
GPU_RESET_BUDGET = 15
MACOS_OWN_LANE_HARNESSES = frozenset({("app", "webkit_native"), ("app", "webkit_tab_stores")})
MACOS_SCALE_PARTS = ("owner", "auto-hiding-sidebar", "tabs-on-top")
MACOS_WEBKIT_NATIVE_PARTS = ("videos", "framed-videos", "last", "pages")
MACOS_HARNESS_PARTS = {
    ("ui", "scale"): ("ARDIA_SCALE_PART", MACOS_SCALE_PARTS),
    ("app", "webkit_native"): ("ARDIA_WEBKIT_NATIVE_PART", MACOS_WEBKIT_NATIVE_PARTS),
}
WINDOWS_RACE_LAB_PREFIX = "race_lab::"
WINDOWS_RACE_LAB_THREADS = 2
WINDOWS_EARLY_WORKERS = 2
MACOS_ENGINE_PROBES = "engine/integration/macos::"
MACOS_ENGINE_PROBE_WEIGHTS = (
    ("macos::kept_panels::", 1400),
    ("macos::pip_auto_reopen::", 600),
    ("macos::pip_document_window::", 500),
)
MACOS_ISOLATED_TESTS = (
    MACOS_ENGINE_PROBES,
    "app/app/platform::messaging::tests::macos::launch_sync_writes_manifests_synchronously_before_returning_and_hits_warm_stamp",
    "app/app/platform::power_up::platform::glow_timing::",
    "app/integration/dev_hot_tokens::",
    "app/integration/platform::dev_hot_tokens::",
    "app/integration/profile_move_decline::",
    "gpui_apple/gpui_apple/metal_renderer::tests::a_hidden_window_keeps_exactly_its_current_chrome",
    "gpui_macos/gpui_macos/metal_prewarm::tests::first_",
    "gpui_macos/gpui_macos/window::layout_writes::",
)
MACOS_APPLE_SINGLETON_WEIGHTS = {
    "metal_renderer::tests::a_hidden_window_keeps_exactly_its_current_chrome": 1000,
}
LIBTEST_CHUNK_TESTS = 4
LIBTEST_MACOS_CHUNK_TESTS = 24
MACOS_INTEGRATION_CHUNK_TESTS = 8
MACOS_APP_SINGLETON_WEIGHTS = {
    "platform::adversarial_tests::macos::adversarial_sqlite_and_plist_importers_cover_all_five_browsers_without_leaks": 520,
    "platform::power_up::platform::glow_timing::the_intro_shows_every_frame_at_120_hz_and_pauses_through_a_stall": 460,
    "platform::update_prewarm::tests::an_incomplete_teardown_keeps_parked_installs_until_their_own_deadline": 310,
    "platform::app_icon_choice::platform::tests::concurrent_macos_bundle_icon_writes_serialize_without_crashing": 220,
    "platform::update_prewarm::tests::launch_services_unregistration_finishes_before_the_install_proceeds": 150,
    "platform::power_up::platform::glow_pixels::the_page_glow_stays_smooth_in_a_deep_color_window": 145,
    "platform::power_up::platform::rays::the_page_blends_stops_in_oklab_and_follows_the_origin": 140,
    "platform::native_ui::file_icon_tests::a_file_icon_is_drawn_as_png_bytes": 108,
    "platform::power_up::platform::rays::the_halo_tapers_before_every_border_in_both_modes": 105,
    "platform::update_prewarm::tests::a_leader_that_exits_first_still_takes_its_descendants_down_before_proceed": 97,
    "platform::config_settings_tests::config_settings_apply_at_start_win_when_the_file_changes_and_report_problems": 89,
    "platform::update_prewarm::tests::install_hold_timeout_proceeds_only_after_the_whole_group_is_gone": 59,
    "platform::update_prewarm::tests::prewarm_timeout_kills_the_child": 43,
}
MACOS_LIBTEST_WEIGHTS = (
    ("platform::bundle_script::packaging_without_chromium_", 1130),
    ("platform::bundle_script::two_builds_", 500),
    ("platform::toast_icons::the_copied_check_reveal_", 330),
    ("platform::adversarial_tests::macos::adversarial_sqlite_", 290),
    ("update_prewarm::tests::an_incomplete_teardown_", 280),
    ("platform::folder_watch::tests::nested_missing_target_", 170),
    ("platform::folder_watch::tests::writes_beside_a_missing_folder_", 150),
    ("platform::folder_watch::tests::writing_into_a_watched_folder_", 80),
    ("platform::power_up::platform::glow_timing::", 70),
    ("platform::control_files::", 60),
)
LIBTEST_RACE_CHUNK_TESTS = 1
CONTROL_WRITE_ORDERINGS = "race_lab::control_writes::class6_a_reply_only_writes_while_its_request_is_still_the_latest"
WINDOWS_RACE_WEIGHTS = {CONTROL_WRITE_ORDERINGS: 5400}
WINDOWS_BESIDE_HARNESSES_WEIGHTS = {
    "plugins::os_fs::tests::a_reader_never_puts_two_versions_together": 1200,
    "platform::backend::notifications::toast::tests::runs_that_never_finish_are_stopped_at_the_deadline_with_their_output": 1000,
    "hosted_desktop::tests::nothing_starts_after_a_quit_that_ran_out_of_time_to_save": 1000,
    "fast::tests::held_keys::on_windows_only_repeats_of_a_key_whose_window_closed_are_dropped": 800,
    "fast::tests::held_keys::on_x11_another_key_that_stays_down_changes_nothing": 800,
    "plugins::programs::tests::concurrent_readers_always_find_the_launcher_and_both_version_pointers": 900,
    "fast::tests::held_keys::on_x11_only_repeats_of_a_key_whose_window_closed_are_dropped": 800,
    "platform::backend::updater::platform::desktop::tests::every_order_of_click_reply_timeout_check_and_quit_ends_a_click_once": 200,
}
WINDOWS_SINGLETON_WEIGHTS = {
    **WINDOWS_BESIDE_HARNESSES_WEIGHTS,
}
FIXED_WAITS = (
    ("control_events::regressions::a_newer_typed_navigation_is_never_overwritten_by_an_older_answer", 170),
    ("control_events::regressions::app_link_openings::a_tab_opened_for_a_mail_link_stays_out_of_the_sidebar_while_the_mail_app_is_found", 170),
    ("control_events::regressions::app_link_openings::a_tab_that_arrives_already_on_a_mail_link_stays_out_of_the_sidebar", 170),
    ("platform::backend::system_state::tests::memory_pressure_still_arrives_", 340),
    ("hosted_desktop::tests::nothing_starts_after_a_quit_", 340),
    ("pin_handoff::open_in_split_view_splits_the_clicked_pin_", 340),
    ("pin_handoff::a_pin_isnt_split_after_all_", 340),
    ("challenge::a_held_tab_announces_", 300),
    ("socket_methods::a_handoff_whose_client_closes_", 210),
)
LIBTEST_WAITING_LANES = 2
LIBTEST_WAITING_TESTS = (
    *(name for name, _ in FIXED_WAITS),
    "shutdown_exit::a_",
    "shutdown_exit::stalled_sync_",
    "shutdown_exit::usage_counts_stuck_",
    "drain_store_stuck::",
    "hosted_desktop::tests::a_stuck_write_",
    "platform::backend::notifications::freedesktop::tests::an_unanswered_",
)
LIBTEST_SINGLETON_WEIGHTS = (
    ("stateright_adapters::model::pinned_peers", 630),
    ("translate::waits::no_order_of_events_starts_a_translation_nobody_waits_for_or_loses_one_somebody_does_part_two", 540),
    ("translate::waits::no_order_of_events_starts_a_translation_nobody_waits_for_or_loses_one_somebody_does_part_three", 480),
    ("tests::closed_tab_page_focus::no_control_on_an_internal_page_", 410),
    ("translate::waits::no_order_of_events_starts_a_translation_nobody_waits_for_or_loses_one_somebody_does_part_one", 400),
    ("tests::config_matrix::the_fast_matrix_matches_its_baseline_for_keys_in_the_sidebar", 380),
    ("translate::waits::no_order_of_events_starts_a_translation_nobody_waits_for_or_loses_one_somebody_does_part_four", 380),
    ("tests::top_apps_boundary::a_row_swept_across_", 370),
    ("shutdown_exit::a_", 350),
    ("shutdown_exit::stalled_sync_", 350),
    ("shutdown_exit::usage_counts_stuck_", 350),
    ("platform::backend::notifications::freedesktop::tests::an_unanswered_", 350),
    ("tests::command_bar_soak::new_tab_opens_the_bar_after_every_three_things_that_can_happen", 340),
    ("drain_store_stuck::", 340),
    ("hosted_desktop::tests::a_stuck_write_", 340),
    ("tests::keyboard_owner::no_three_moves_of_the_keyboard_leave_ardia_waiting_for_a_key_the_page_hears", 330),
    ("tests::top_apps_boundary::a_row_held_at_the_edge_of_six_top_apps_settles_from_below", 320),
    ("tests::window_buttons::linux_window_buttons_never_sit_on_the_page_", 290),
    ("store::writer_tests::stateright_store::stateright_store", 280),
    ("sidebar::drag::incoming_tests::every_row_reads_the_target_", 260),
    ("tests::peek_split_find::peek_commands_close_promote_zoom_mute_and_find_", 250),
    ("tests::motion_check::folds_keep_drawing_when_only_their_own_frame_requests_drive_them", 250),
    ("tests::config_matrix::the_fast_matrix_matches_its_baseline_for_reveal_in_the_sidebar", 240),
    ("tests::top_apps_boundary::a_row_held_at_the_edge_of_six_top_apps_", 210),
    ("tests::config_matrix::the_fast_matrix_matches_its_baseline_for_outer_folds_with_the_active_tab_", 210),
    ("tests::config_matrix::the_fast_matrix_matches_its_baseline_for_inner_folds_in_the_sidebar", 210),
    ("tests::config_matrix::a_motion_case_never_runs_", 200),
    ("fast::tests::layers_oracle::accessibility_trees_built_through_scroll_layers_", 200),
    (CONTROL_WRITE_ORDERINGS, 190),
    ("adapters::pinned::told_pages::tests::every_order_of_visits_", 190),
    ("tests::top_apps_scale::top_apps_keep_their_columns_on_1x_and_3x_displays", 180),
    ("tests::config_matrix::the_fast_matrix_matches_its_baseline_for_folds_in_the_top_strip", 170),
    ("tests::picture_tab_click::a_double_click_works_if_", 170),
    ("tests::window_buttons::linux_window_buttons_leave_the_page_with_", 170),
    ("adapters::history::same_page_tests::no_order_of_visits_", 170),
    ("coordinator::quit::saving::tests::answers::a_yes_that_waits_for_a_rejected_update_", 170),
    ("tests::viewless_page_focus_walk::a_page_switched_to_gets_the_keyboard_once_nothing_covers_it_", 160),
    ("tests::titlebar_double_click_targets::double_clicking_any_top_bar_control_high_or_centred_never_zooms", 160),
    ("tests::top_apps_scale::top_apps_keep_their_columns_at_every_fractional_scale", 160),
    ("tests::split_panels::every_panel_keeps_its_size_", 160),
    ("tests::new_tab_keeps_pins::command_t_then_an_address_", 160),
    ("tests::top_apps_scale::top_apps_keep_their_columns_", 160),
    ("coordinator::quit::saving::tests::answers::an_answer_about_downloads_", 160),
    ("tests::config_matrix::the_fast_matrix_matches_its_baseline_for_keys_in_the_top_strip", 150),
    ("import_run::tests::patience::a_part_that_never_answers_", 150),
    ("coordinator::quit::saving::tests::answers::an_answer_to_the_quit_warning_", 150),
    ("stateright_sync", 140),
    ("fast::tests::held_keys::on_", 140),
    ("popovers::context_menu::menu_window_tests::the_widest_row_is_whole_", 140),
    ("tests::command_bar_soak::new_tab_still_opens_the_bar_after_hours_of_use", 130),
    ("tests::window_buttons::linux_window_buttons_never_sit_on_a_side_panel_", 120),
    ("fast::tests::layers_oracle::frames_drawn_through_scroll_layers_", 120),
    ("tests::motion_check_search::every_row_count_change_", 120),
    ("stateright_adapters::model::bookmark_peers", 110),
    ("tests::profile_swipe_backdrop::raster_top_strip_light_colour", 100),
    ("model_check::panes::mirrors", 100),
    ("stateright_adapters::model::settings_and_tabs_peers", 100),
    ("a_key_added_again_after_its_deletion_", 100),
    ("three_devices_keep_a_deletion", 100),
    ("fast::tests::layers_oracle::list_frames_drawn_through_scroll_layers_", 80),
    ("model_check::profiles::layouts", 80),
    ("model_check::panes::panes", 80),
    ("gpui_chaos_isolation::seeded_shared_top_apps_and_link_isolation", 70),
    ("model_check::bookmarks::bookmarks", 70),
    ("tests::titlebar_double_click_targets::right_clicking_top_bar_controls_does_not_open_the_window_menu", 70),
    ("fast::tests::oracle::incremental_", 70),
    ("tests::window_buttons::linux_window_buttons_never_sit_on_a_", 70),
    ("two_keys_survive_old_listings_", 70),
    ("a_deletion_holds_through_a_crash_", 70),
    ("nothing_is_lost_while_one_device_", 70),
    ("tests::ntp_placement::command_t_in_minimalism_after_an_engine_backed_new_tab_", 60),
    ("model_check::profiles::profiles", 60),
    ("groups_placement_io_scale::scale_benchmarks_groups_placement_cycle_pin_unload_and_bookmarks", 40),
    ("store::harness::scenarios::the_store_keeps_every_invariant_at_every_crash_point_and_failed_write", 40),
    ("store::a_stale_base_is_refused_so_a_dispatch_in_between_is_never_lost", 40),
    ("store::harness::scenarios::migrating_each_legacy_shape_keeps_the_safety_invariants_at_every_crash_point", 40),
    ("tests::config_matrix::the_fast_matrix_matches_its_baseline_for_", 40),
    ("tests::window_forget::a_closed_browser_window_leaves_no_per_window_state_", 40),
    ("model_check::group_edits::nesting", 40),
    ("tests::nested_fold::nested_folds_of_400_tabs_", 30),
    ("model_check::profiles::lifecycle", 30),
    *FIXED_WAITS,
    ("tests::a11y_coverage::old_labels_in_onboarding_checkboxes", 20),
    ("tests::a11y_coverage::old_labels_in_onboarding_choices", 20),
    ("adopt::tests::backup_manifest_scan_and_partial_limits_are_enforced", 20),
    ("tests::a11y_coverage::old_labels_in_live_folders", 20),
    ("tests::top_app_popout::background_tile_in_top_strip", 20),
    ("logging::tests::stalled_stderr_", 20),
    ("tests::sidebar_mouse_buttons::the_side_buttons_slide_the_pages_like_a_swipe", 20),
    ("reduce_scale::a_page_update_and_a_tab_switch_cost_at_scale", 20),
    ("tests::toast_frames::copying_again_keeps_the_shown_toast_", 20),
    ("tests::peek_glass::", 20),
    ("store::migrate::tests::every_recorded_crash_", 20),
    ("action_sequences::any_sequence_of_actions_keeps_the_state_consistent", 20),
    ("gpu_access::tests::without_a_bundle_the_notice_says_to_reopen_and_times_out", 20),
    ("model_check::group_edits::group_edits", 20),
    ("race_lab::", 20),
    ("adopt::tests::", 20),
    ("shutdown_exit::", 20),
    ("pip_auto_reopen::", 20),
    ("pip_document_window::", 20),
    ("onboarding::setup_code::tests::lines_describe_what_a_code_brings", 20),
    ("sidebar::strip_counts::tests::scrolls_stalls_and_picks_after_a_scroll_", 20),
    ("popovers::toast::tests::a_pointer_that_jumps_to_the_next_toast_", 20),
    ("site::tests::prompt_input_waits_for_the_prompt_to_settle", 20),
    ("extension_package::tests::missing_manifest_and_bad_locales_", 20),
)
LINUX_HARNESS_SECONDS = {
    ("gpui_platform", "attached_linux"): 44,
    ("app", "refusal_dialog_attached"): 3,
    ("app-host", "fake_engine"): 5,
    ("ui", "shots"): 23,
}
LINUX_WEIGHT_PER_HARNESS_SECOND = 80
LINUX_TEST_WEIGHTS = {"sync": 16}
LIBTEST_SECRET_SERVICE_WEIGHT = 8
LIBTEST_CHUNK_CHARS = 12000
LIBTEST_SLOW_SECONDS = 5
LIBTEST_STARTED = re.compile(r"^test (\S+)(?: - [a-z ]+)? \.\.\. ", re.MULTILINE)
LIBTEST_OUTCOME = re.compile(r"^test (\S+)(?: - [a-z ]+)? \.\.\. (ok|FAILED|ignored)\b", re.MULTILINE)
LIBTEST_FAILURE = re.compile(r"^---- (\S+) stdout ----$", re.MULTILINE)
LIBTEST_LATE_OUTCOME = re.compile(r"^(?:ok|FAILED|ignored)\b")
UTF8_OUTPUT = {"encoding": "utf-8", "errors": "replace"}
LIBTEST_LIST_SUMMARY = re.compile(r"^(\d+) tests?, \d+ benchmarks?$", re.MULTILINE)
MACOS_APP_HARNESS = ("app", "macos_harnesses")
MACOS_ATTACHED_HARNESSES = frozenset({("gpui_platform", "attached_macos")})
MACOS_RENDERER_FREE_SCALE = ("ui", "scale")
MACOS_ATTACHED_COMPATIBLE_TARGETS = frozenset({
    ("fs", "fs"),
    ("hotpatch", "ardia-hotpatch"),
    ("import-readers", "import_readers"),
    ("platform", "platform"),
    ("profile", "profile"),
    ("sync", "sync"),
    ("gpui", "gpui"),
})
MACOS_ATTACHED_COMPATIBLE_MODULES = (
    "app/integration/platform::bundle_script::",
    "app/app/platform::adversarial_tests::macos::",
    "app/app/platform::folder_watch::tests::",
    "app/app/platform::update_prewarm::tests::",
)
FILESYSTEM_CALL = re.compile(
    r"\b(?:symlink(?:_dir|_file)?|link_dir|links::link|hard_link|canonicalize|same_folder(?:_in)?|dir_identity_match)\("
)
MACOS_ONLY_TEST_CRATES = frozenset({"gpui_macos", "gpui_apple", "webkit", "hotpatch", "platform"})
WINDOWS_ONLY_TEST_CRATES = frozenset({"gpui_windows", "platform"})
LINUX_TESTS_MANIFEST = "manifest.json"
LINUX_TESTS_ARCHIVE = "linux-tests.tar.zst"
LINUX_ZSTD_WINDOW = "--long=27"
STICKY_PRUNE_CUTOFF_SECONDS = 43200
STICKY_DOWNLOADS = (
    "cargo/registry/cache/*/*", "cargo/registry/src/*/*", "cargo/git/checkouts/*/*",
    "cargo-registry/cache/*/*", "cargo-registry/src/*/*", "cargo-git/checkouts/*/*",
    "gradle/caches/modules-2/files-2.1/*/*/*",
)
CLIPPY_INCREMENTAL_UNITS = (
    ("app-", 2), ("ui-", 1), ("integration-", 2), ("macos_harnesses-", 1),
    ("engine-", 2), ("state-", 1), ("webkit-", 2),
)
MACOS_INCREMENTAL_UNITS = (
    ("app-", 2), ("ui-", 2), ("state-", 2), ("engine-", 2), ("webkit-", 2),
    ("integration-", 2), ("macos_harnesses-", 1),
)
WINDOWS_INCREMENTAL_UNITS = (
    ("app-", 1), ("ui-", 1), ("state-", 1), ("engine-", 1),
)
WINDOWS_TEST_INCREMENTAL_UNITS = (
    ("app-", 2), ("ui-", 2), ("state-", 2), ("engine-", 2), ("integration-", 1), ("gpui-", 2),
)
WINDOWS_TESTS_MANIFEST = "manifest.json"
WINDOWS_TESTS_ARCHIVE = "tests.tar.zst"
ELF_MAGIC = b"\x7fELF"
HASHED_EXECUTABLE = re.compile(r"^(.+)-([0-9a-f]{16})(\.exe)?$")
GPUI_WINDOWS_CHECKS = (
    ("window icon", "window_icon::", (), 7),
    ("foreign window shade", "foreign_window_shade::", ("--test-threads=1",), 11),
    ("window frame", "window_frame::", ("--test-threads=1",), 15),
    ("taskbar icon", "taskbar_icon::", ("--test-threads=1",), 7),
    ("file dialogs", "dialog::tests::", ("--include-ignored", "--test-threads=1"), 16),
    ("real clipboard", "clipboard::native_tests::", ("--ignored", "--test-threads=1"), 5),
    ("shadow knockout", "fast::layers::tests::a_knocked_out_shadow", (), 1),
)


def expected_macos_harnesses(packages, *, run_visual=False, run_attached=False, root=REPO):
    harnesses = []
    for package in packages:
        known = set(MACOS_HARNESSES.get(package, ())) | set(NON_MACOS_HARNESSES.get(package, ()))
        if package == "gpui_platform":
            known |= {"attached_macos", "attached_linux", "attached_windows"}
        actual = manifest_custom_harnesses(package, root=root)
        unknown = sorted(actual - known)
        if unknown:
            raise ValueError(f"{package} has unclassified harness=false test(s): {unknown}")
        missing = sorted(set(MACOS_HARNESSES.get(package, ())) - actual)
        if missing:
            raise ValueError(f"{package} is missing declared macOS harness(es): {missing}")
    if "app" in packages:
        harnesses += [("app", name) for name in MACOS_HARNESSES["app"]]
    if "engine" in packages:
        harnesses += [("engine", name) for name in MACOS_HARNESSES["engine"]]
    if "gpui_macos" in packages:
        harnesses += [("gpui_macos", name) for name in MACOS_HARNESSES["gpui_macos"]]
    if run_visual and "ui" in packages:
        harnesses += [("ui", name) for name in MACOS_HARNESSES["ui"]]
    if run_attached:
        harnesses.append(("gpui_platform", "attached_macos"))
    return harnesses


def bounded(timeout, label):
    return TEST_DEADLINE.bound(timeout, label)


def invoke(command):
    print("+", *(str(part) for part in command[:12]), flush=True)
    subprocess.run(command, check=True, timeout=bounded(COMMAND_TIMEOUT, Path(str(command[0])).name))


def capture(command, show=False, *, env=None):
    label = Path(str(command[0])).name
    limit = bounded(COMMAND_TIMEOUT, label)
    end = time.monotonic() + limit
    with tracked_child(command, label, text=True, stdout=subprocess.PIPE, env=env) as process:
        while True:
            try:
                output, _ = process.communicate(timeout=min(SIGNAL_CHECK_SECONDS, max(0, end - time.monotonic())))
                break
            except subprocess.TimeoutExpired as error:
                if time.monotonic() >= end:
                    raise subprocess.TimeoutExpired(command, limit, output=error.output) from None
    result = subprocess.CompletedProcess(command, process.returncode, output)
    if show or result.returncode:
        print(result.stdout, end="", flush=True)
    result.check_returncode()
    return result.stdout


def package_flags(packages, harnesses=()):
    build_packages = sorted(set(packages) | {pkg for pkg, _ in harnesses})
    flags = [arg for package in build_packages for arg in ("-p", package)]
    for package in ("import-readers", "fs", "platform", "sync", "webkit", "state", "theme"):
        if package in build_packages:
            flags += ["--features", f"{package}/test-hooks"]
    if "test-features" in build_packages:
        flags += ["--features", "test-features/harnesses"]
    harness_set = set(harnesses)
    if ("app", "refusal_dialog_attached") in harness_set:
        flags += ["--features", "app/attached-harness"]
    if ("gpui_platform", "attached_linux") in harness_set:
        flags += ["--features", "gpui_platform/x11"]
    return flags


def workspace_packages():
    metadata = json.loads(capture([
        "cargo", "metadata", "--locked", "--no-deps", "--format-version", "1",
    ]))
    return {item["name"]: item for item in metadata["packages"]}


def workspace_manifest_names(workspace=None):
    workspace = workspace if workspace is not None else workspace_packages()
    return {Path(item["manifest_path"]).resolve(): name for name, item in workspace.items()}


def cargo_profile_flags(*, focused_macos=False, focused=False):
    if os.environ.get("CARGO_PROFILE_TEST_OPT_LEVEL") == "0":
        flags = [
            "--config", "profile.test.package.gpui.opt-level=1",
        ]
        if focused or focused_macos:
            for package in ("state", "storage", "sync", "sync-merge"):
                flags += ["--config", f"profile.test.package.{package}.opt-level=0"]
        else:
            flags += [
                "--config", "profile.test.package.state.opt-level=2",
                "--config", "profile.test.package.sync.opt-level=2",
                "--config", "profile.test.package.sync-merge.opt-level=2",
            ]
        extra = os.environ.get("GPUI_TEST_EXTRA_CONFIG", "").strip()
        if extra:
            for item in extra.split():
                flags += ["--config", item]
        return flags
    return []


def is_local_package(package_id):
    return package_id.startswith("path+file:")


def prune_stale_executables(active_executables):
    active_set = set()
    managed = {}
    for exe in active_executables:
        path = Path(exe)
        match = HASHED_EXECUTABLE.match(path.name)
        if not match or not path.parent.is_dir():
            continue
        resolved = path.resolve()
        active_set.add(resolved)
        managed.setdefault(resolved.parent, set()).add((match.group(1), match.group(3) or ""))
    pruned = 0
    reclaimed = 0
    for folder, keys in managed.items():
        for entry in folder.iterdir():
            if entry.is_symlink() or not entry.is_file():
                continue
            match = HASHED_EXECUTABLE.match(entry.name)
            if not match:
                continue
            if (match.group(1), match.group(3) or "") not in keys:
                continue
            resolved = entry.resolve()
            if resolved in active_set:
                continue
            try:
                reclaimed += entry.stat().st_size
                entry.unlink()
                pruned += 1
            except OSError:
                pass
    if pruned:
        print(f"==> pruned {pruned} stale test executable(s) ({reclaimed / 2**20:.0f} MiB)", flush=True)
    return pruned, reclaimed


LEGACY_ARTIFACT = re.compile(
    r"-([0-9a-f]{16})(?:\.(?:rlib|rmeta|d|dylib|so|a|exe|dll|pdb|exp|ilk|(?:dll\.)?lib|(?:.+\.)?rcgu\.o(?:bj)?))?$"
)


RUSTC_SESSION = re.compile(r"(s-[0-9a-z]+-[0-9a-z]+)(?:-([0-9a-z]+)|\.lock)")
TEST_TARGETS = ("test-lib-", "test-bin-", "test-integration-test-")


def default_features_enabled(metadata):
    features = metadata.get("features") or {}
    if "default" not in features:
        return set()
    enabled = {"default"}
    pending = list(features["default"])
    while pending:
        name = pending.pop()
        if name in enabled:
            continue
        enabled.add(name)
        pending.extend(features.get(name, ()))
    return enabled


def workspace_executable_targets():
    declared = {}
    for package, metadata in workspace_packages().items():
        defaults = default_features_enabled(metadata)
        stems = set()
        for target in metadata["targets"]:
            name = target["name"]
            if "test" in target["kind"]:
                stems.add("test-integration-test-" + name)
            elif "bin" in target["kind"]:
                required = target.get("required-features") or ()
                if set(required).issubset(defaults):
                    stems.add("bin-" + name)
                    if target.get("test") is not False:
                        stems.add("test-bin-" + name)
            elif target.get("test") is not False:
                stems.add("test-lib-" + name)
        declared[package] = stems
    return declared


def gated_workspace_bins(declared):
    if not declared:
        return set()
    live_bins = {stem[4:] for stems in declared.values() for stem in stems if stem.startswith("bin-")}
    gated = set()
    for package, metadata in workspace_packages().items():
        if package not in declared:
            continue
        for target in metadata["targets"]:
            if "bin" in target["kind"] and target["name"] not in live_bins:
                gated.add(target["name"])
    return gated


def cargo_units(directory, active, *, test_cache=False):
    outputs = {path if path.name == "out" else path.parent for path in active}
    promoted = {}
    for path in active:
        if path.parent != directory:
            continue
        if path.suffix in (".rlib", ".so", ".dylib", ".dll", ".a", ".lib"):
            promoted.setdefault("lib-" + path.stem.removeprefix("lib"), []).append(path)
        elif path.suffix in ("", ".exe"):
            promoted.setdefault("bin-" + path.stem, []).append(path)
    deps = {
        match[1] for path in active
        if path.parent == directory / "deps" and (match := LEGACY_ARTIFACT.search(path.name))
    }
    for pattern in ("build/*/*/fingerprint/*.json", ".fingerprint/*/*.json"):
        for path in directory.glob(pattern):
            folder = path.parent
            if folder.name == "fingerprint":
                unit = folder.parent
                package, digest = unit.parent.name, unit.name
                selected = unit / "out" in outputs
                for artifact in promoted.get(path.stem, ()):
                    copy = unit / "out" / artifact.name.replace("-", "_")
                    if copy.is_file() and (
                        copy.samefile(artifact) or filecmp.cmp(copy, artifact, shallow=False)
                    ):
                        selected = True
                        if package == "app" and path.stem == "bin-ardia":
                            active.add(copy)
            else:
                unit = folder
                package, _, digest = folder.name.rpartition("-")
                selected = (
                    digest in deps
                    or directory / "build" / folder.name in outputs
                    or directory / "build" / folder.name / "out" in outputs
                )
                if not selected:
                    for artifact in promoted.get(path.stem, ()):
                        candidates = (
                            directory / "deps" / f"{artifact.stem.replace('-', '_')}-{digest}{artifact.suffix}",
                            directory / "deps" / artifact.name.replace("-", "_"),
                        )
                        if any(
                            copy.is_file() and (copy.samefile(artifact) or filecmp.cmp(copy, artifact, shallow=False))
                            for copy in candidates
                        ):
                            selected = True
                            break
            if not package or not re.fullmatch("[0-9a-f]{16}", digest):
                continue
            if path.resolve() != path:
                raise ValueError(f"ambiguous Cargo fingerprint {path}")
            data = json.loads(path.read_text())
            key = (directory, package, path.stem, None if test_cache else data["profile"], data["compile_kind"])
            encoded = path.with_suffix("").read_text().strip()
            dependencies = [dep[3] for dep in data["deps"]]
            if not re.fullmatch("[0-9a-f]{16}", encoded) or not all(isinstance(dep, int) for dep in dependencies):
                raise ValueError(f"unknown Cargo fingerprint format {path}")
            fingerprint = int.from_bytes(bytes.fromhex(encoded), "little")
            variant = (key, data["profile"], data.get("features"), data.get("path"))
            if path.stem.startswith("run-build-script-"):
                variant += (tuple(dependencies),)
            yield unit, key, fingerprint, dependencies, selected, path, variant


def cargo_dependency_closure(units, providers, roots):
    live = set(roots)
    pending = list(live)
    while pending:
        for dependency in units[pending.pop()][2]:
            for provider in providers.get(dependency, ()):
                if provider not in live:
                    live.add(provider)
                    pending.append(provider)
    return live


def hashed_cargo_output(unit, name, suffix):
    if unit.parent.name == ".fingerprint":
        folder, digest = unit.parent.parent / "deps", unit.name.rsplit("-", 1)[1]
    else:
        folder, digest = unit / "out", unit.name
    return folder / f"{name.replace('-', '_')}-{digest}{suffix}"


def cargo_dep_info_paths(path, package_root, target_root_dir):
    try:
        data = path.read_bytes()
    except OSError:
        return None
    if len(data) < 10:
        return None
    version = int.from_bytes(data[0:4], "little")
    if version != 1 or data[4] != 0xFF or data[5] != 1:
        return None
    count = int.from_bytes(data[6:10], "little")
    offset = 10
    paths = []
    for _ in range(count):
        if offset + 5 > len(data):
            return None
        kind = data[offset]
        length = int.from_bytes(data[offset + 1:offset + 5], "little")
        offset += 5
        if offset + length + 1 > len(data):
            return None
        try:
            text = data[offset:offset + length].decode("utf-8")
        except UnicodeDecodeError:
            return None
        offset += length
        checksum = data[offset]
        offset += 1
        if checksum != 0:
            return None
        if kind == 0:
            if package_root is None:
                continue
            paths.append(package_root / text)
        elif kind == 1:
            paths.append(target_root_dir / text)
        elif kind == 2:
            paths.append(Path(text))
        else:
            return None
    return paths


def unit_compiled_inputs_stale(unit, key, package_roots, cutoff_ns):
    directory, package, target, _, _ = key
    folder = unit if unit.parent.name == ".fingerprint" else unit / "fingerprint"
    dep_info = folder / f"dep-{target}"
    stamp = folder / "invoked.timestamp"
    if not (dep_info.is_file() and stamp.is_file()):
        return False
    try:
        threshold = max(cutoff_ns, stamp.stat().st_mtime_ns)
    except OSError:
        return False
    paths = cargo_dep_info_paths(dep_info, package_roots.get(package), directory.parent)
    if not paths:
        return False
    for path in paths:
        if not path.is_symlink():
            try:
                if path.stat().st_mtime_ns > threshold:
                    return True
            except OSError:
                pass
    return False


def outdated_test_binaries(units, providers, current, active, declared):
    if not declared:
        return
    linked = {}
    for unit in current:
        (_, package, target, _, _), fingerprint, _ = units[unit]
        if package in declared and target.startswith("lib-") and len(providers[fingerprint]) == 1:
            library = hashed_cargo_output(unit, "lib" + target[4:], ".rlib")
            if library in active and library.is_file():
                linked[fingerprint] = library.stat().st_mtime_ns
    referenced = {dep for _, _, deps in units.values() for dep in deps}
    candidates = []
    for unit, (key, fingerprint, dependencies) in units.items():
        _, package, target, _, _ = key
        if unit in current or fingerprint in referenced or package not in declared or not target.startswith(TEST_TARGETS):
            continue
        name = next(target[len(prefix):] for prefix in TEST_TARGETS if target.startswith(prefix))
        binary = hashed_cargo_output(unit, name, ".exe" if sys.platform == "win32" else "")
        if binary.is_file() and not binary.is_symlink():
            candidates.append((unit, key, dependencies, binary.stat().st_mtime_ns))
    if not candidates:
        return
    package_roots = None
    stale_dep_cache = {}

    def dep_unit_stale(dep_unit, cutoff_ns):
        cached = stale_dep_cache.get((dep_unit, cutoff_ns))
        if cached is not None:
            return cached
        dep_key = units[dep_unit][0]
        if dep_key[1] not in declared:
            stale_dep_cache[(dep_unit, cutoff_ns)] = False
            return False
        nonlocal package_roots
        if package_roots is None:
            package_roots = {
                pkg: Path(meta["manifest_path"]).parent for pkg, meta in workspace_packages().items()
            }
        result = unit_compiled_inputs_stale(dep_unit, dep_key, package_roots, cutoff_ns)
        stale_dep_cache[(dep_unit, cutoff_ns)] = result
        return result

    for unit, key, dependencies, modified in candidates:
        transitive = cargo_dependency_closure(units, providers, [unit]) - {unit}
        if any(linked.get(dep, 0) > modified for dep in dependencies) or any(
            linked.get(units[dep_unit][1], 0) > modified for dep_unit in transitive
        ):
            yield unit
            continue
        if dep_unit_stale(unit, modified) or any(
            dep_unit not in current and dep_unit_stale(dep_unit, modified) for dep_unit in transitive
        ):
            yield unit


def propagate_stale_dependencies(units, providers, current, reasons, variants):
    live = cargo_dependency_closure(units, providers, current)
    consumers = {}
    for unit, (_, _, dependencies) in units.items():
        for dependency in dependencies:
            consumers.setdefault(dependency, []).append(unit)
    retained = {variants[unit] for unit in units if unit not in reasons}
    stale = {
        unit for unit, reason in reasons.items()
        if reason == "deleted targets" or (reason == "superseded" and variants[unit] in retained)
    } - live
    pending = list(stale)
    while pending:
        fingerprint = units[pending.pop()][1]
        if not all(provider in stale for provider in providers[fingerprint]):
            continue
        for unit in consumers.pop(fingerprint, ()):
            if unit not in stale and unit not in live:
                reasons[unit] = "superseded"
                stale.add(unit)
                pending.append(unit)


def stale_cargo_units(directories, active, focused_packages=(), *, cutoff=None, complete_graph=False, test_cache=False, declared=None):
    if declared is None:
        declared = workspace_executable_targets() if test_cache else {}
    units = {}
    variants = {}
    current = set()
    replaced = set()
    newest = {}
    for directory in directories:
        records = cargo_units(directory, active, test_cache=test_cache)
        for unit, key, fingerprint, dependencies, selected, path, variant in records:
            if unit in units:
                raise ValueError(f"ambiguous Cargo fingerprint {unit}")
            units[unit] = (key, fingerprint, dependencies)
            variants[unit] = variant
            if cutoff is not None or test_cache:
                modified = path.stat().st_mtime
                if key not in newest or modified > newest[key][0]:
                    newest[key] = (modified, unit)
                if cutoff is not None:
                    selected = modified >= cutoff
            if selected:
                current.add(unit)
                replaced.add(key)
    if cutoff is not None:
        current.update(unit for _, unit in newest.values())
        replaced.update(newest)

    if complete_graph and not current:
        raise ValueError("no active Cargo units found")
    providers = {}
    reasons = {}
    for unit, (key, fingerprint, dependencies) in units.items():
        providers.setdefault(fingerprint, []).append(unit)
        _, package, target, _, _ = key
        deleted = (package in declared and target.startswith((*TEST_TARGETS, "bin-"))
                   and target not in declared[package])
        unused = package in focused_packages and target.startswith(TEST_TARGETS)
        superseded = key in replaced or (test_cache and unit != newest[key][1])
        if (complete_graph or superseded or unused or deleted) and unit not in current:
            reasons[unit] = "deleted targets" if deleted else "superseded" if superseded else "unselected"
    native_cache = test_cache and not complete_graph and cutoff is None
    if native_cache:
        propagate_stale_dependencies(units, providers, current, reasons, variants)
    live = cargo_dependency_closure(units, providers, units.keys() - reasons.keys())
    stale = {unit: reason for unit, reason in reasons.items() if unit not in live}
    if native_cache:
        for unit in outdated_test_binaries(units, providers, current, active, declared):
            stale.setdefault(unit, "superseded")
    return stale


def prune_stale_artifacts(active, directories=None, *, focused_packages=(), cutoff=None, complete_graph=False, test_cache=False):
    if not active and cutoff is None:
        return
    debug = target_root() / "debug"
    try:
        target_dirs = directories or [debug]
        declared = workspace_executable_targets() if test_cache else {}
        stale = stale_cargo_units(
            target_dirs, active, focused_packages, cutoff=cutoff, complete_graph=complete_graph,
            test_cache=test_cache, declared=declared,
        )
        removed = Counter()

        def remove_tree(path, reason):
            if test_cache:
                removed[reason] += sum(
                    (Path(root) / name).lstat().st_size
                    for root, _, files in os.walk(path) for name in files
                )
            shutil.rmtree(path)

        legacy = {}
        deleted_bins = set()
        for unit, reason in stale.items():
            if unit.parent.name == ".fingerprint":
                directory = unit.parent.parent
                if reason == "deleted targets":
                    for marker in unit.glob("bin-*.json"):
                        deleted_bins.add((directory, marker.stem[4:]))
                legacy.setdefault(directory / "deps", {})[unit.name.rsplit("-", 1)[1]] = reason
                build = directory / "build" / unit.name
                if build.is_dir() and build.resolve() == build:
                    remove_tree(build, reason)
            else:
                if reason == "deleted targets" and unit.parent.parent.name == "build":
                    directory = unit.parent.parent.parent
                    for marker in (unit / "fingerprint").glob("bin-*.json"):
                        deleted_bins.add((directory, marker.stem[4:]))
            remove_tree(unit, reason)
        if test_cache and not complete_graph and cutoff is None:
            for name in gated_workspace_bins(declared):
                for directory in target_dirs:
                    deleted_bins.add((directory, name))
        for directory, name in deleted_bins:
            for candidate in (directory / name, directory / f"{name}.exe"):
                if candidate not in active and candidate.is_file() and not candidate.is_symlink():
                    if test_cache:
                        removed["deleted targets"] += candidate.stat().st_size
                    candidate.unlink()
        for deps, hashes in legacy.items():
            if not deps.is_dir() or deps.resolve() != deps:
                continue
            for path in deps.iterdir():
                match = LEGACY_ARTIFACT.search(path.name)
                if match and match[1] in hashes and path.is_file() and not path.is_symlink():
                    removed[hashes[match[1]]] += path.stat().st_size
                    path.unlink()
        if cutoff is not None:
            for directory in directories or [debug]:
                prune_orphaned_build_units(directory, cutoff)
        for name in ("ardia", "ardia.exe"):
            app = debug / name
            if app in active and app.is_file() and any(
                output in active and output.is_file() for output in debug.glob(f"build/app/*/out/{name}")
            ):
                removed["promoted app"] += app.stat().st_size
                app.unlink()
        print(f"==> pruned {len(stale)} stale Cargo units", flush=True)
        if test_cache:
            detail = ", ".join(f"{reason} {removed[reason] / 2**20:.1f} MiB"
                               for reason in ("deleted targets", "superseded", "unselected", "promoted app"))
            print(f"==> removed Cargo artifacts: {detail}", flush=True)
    except (OSError, ValueError, KeyError, IndexError, TypeError, subprocess.SubprocessError) as error:
        print(f"==> stopped Cargo cache pruning: {error}", flush=True)


def sticky_children(directory):
    if directory.is_dir() and directory.resolve() == directory:
        for path in directory.iterdir():
            if not path.is_symlink():
                yield path


def require_incremental(build):
    if not any(sticky_children(target_root() / "debug" / "incremental")):
        raise ValueError(f"{build} left no incremental state to cache; set CARGO_INCREMENTAL=1, because Cargo ignores per-package overrides on CI")


def prune_test_programs(profile, keep=()):
    outputs = [path for path in profile.glob("build/*/*/out") if path.is_dir() and not path.is_symlink()]
    if not outputs:
        raise ValueError(f"no build/<package>/<hash>/out folders in {profile}; Cargo's layout changed or nothing was built")
    removed = size = 0
    for folder in outputs:
        unit = folder.parent
        if unit.parent.name in keep or os.path.lexists(unit / "run"):
            continue
        for path in sticky_children(folder):
            match = HASHED_EXECUTABLE.fullmatch(path.name)
            if match and match[2] == unit.name and path.is_file() and not path.is_symlink():
                size += path.stat().st_size
                removed += 1
                path.unlink()
    print(f"==> pruned {removed} test programs ({size / 2**20:.1f} MiB) in {profile}", flush=True)


def prune_incremental_sessions(unit):
    before = unit.stat()
    sessions, locks = {}, {}
    for path in sticky_children(unit):
        match = RUSTC_SESSION.fullmatch(path.name)
        if match and match[2] and path.is_dir():
            sessions[path] = match[1]
        elif match and not match[2] and path.is_file():
            locks[path] = match[1]
    completed = [path for path in sessions if not path.name.endswith("-working")]
    newest = max(completed, key=lambda path: (path.stat().st_mtime_ns, path.name), default=None)
    for path in sessions:
        if path != newest:
            shutil.rmtree(path, ignore_errors=True)
    for path, session in locks.items():
        if session != sessions.get(newest):
            path.unlink()
    os.utime(unit, ns=(before.st_atime_ns, before.st_mtime_ns))


def stage_incremental(name, units, profile="debug", cutoff=0):
    root = target_root()
    entries = list(sticky_children(root / profile / "incremental"))
    saved = root / name
    shutil.rmtree(saved, ignore_errors=True)
    for prefix, count in units:
        candidates = [path for path in entries if path.name.startswith(prefix) and path.is_dir() and path.stat().st_mtime >= cutoff]
        for path in sorted(candidates, key=lambda path: path.stat().st_mtime_ns, reverse=True)[:count]:
            saved.mkdir(exist_ok=True)
            path.rename(saved / path.name)
            prune_incremental_sessions(saved / path.name)
    return saved.is_dir()


def prune_orphaned_build_units(profile, cutoff):
    fingerprints = profile / ".fingerprint"
    if fingerprints.is_symlink():
        return
    removed = 0
    for package in sticky_children(profile / "build"):
        if not package.is_dir() or os.path.lexists(fingerprints / package.name):
            continue
        units = [path for path in package.iterdir() if re.fullmatch("[0-9a-f]{16}", path.name)]
        if not units and fingerprints.is_dir() and re.fullmatch(".+-[0-9a-f]{16}", package.name) and package.stat().st_mtime < cutoff:
            shutil.rmtree(package)
            removed += 1
        for unit in units:
            if unit.is_symlink() or not unit.is_dir() or unit.stat().st_mtime >= cutoff:
                continue
            if os.path.lexists(unit / "fingerprint") or os.path.lexists(fingerprints / f"{package.name}-{unit.name}"):
                continue
            if not (unit / "out").is_symlink() and (unit / "out").is_dir():
                shutil.rmtree(unit)
                removed += 1
    if removed:
        print(f"==> pruned {removed} orphaned build units in {profile}", flush=True)


def report_build_sizes(build):
    if not build.is_dir() or build.resolve() != build:
        return
    result = subprocess.run(
        ["du", "-k", "-d", "1", build], stdout=subprocess.PIPE, text=True, check=True, timeout=bounded(COMMAND_TIMEOUT, "du"),
    )
    sizes = []
    for line in result.stdout.splitlines():
        size, _, path = line.partition("\t")
        if size.isdecimal() and Path(path).parent == build:
            sizes.append((int(size), Path(path).name))
    for size, name in sorted(sizes, reverse=True)[:5]:
        print(f"==> {size / 1024:.1f} MiB in {build / name}", flush=True)


def evict_sticky_entries(root, profiles, budget, protected=()):
    entries = {}
    for profile in profiles:
        for name in ("incremental", "deps", ".fingerprint", "build"):
            if profile in protected and name != "incremental":
                continue
            for path in sticky_children(profile / name):
                match = LEGACY_ARTIFACT.search(path.name)
                if name == "build" and not match and path.is_dir():
                    for unit in sticky_children(path):
                        entries[unit] = [unit]
                else:
                    key = (profile, match[1]) if match and name != "incremental" else path
                    entries.setdefault(key, []).append(path)

    def priority(group):
        return group[0].parent.name != "incremental", max(path.stat().st_mtime for path in group)

    groups = sorted(entries.values(), key=priority)
    for profile in profiles:
        if profile not in protected:
            groups.extend([path] for path in sticky_children(profile) if path.is_file() or path.name == "examples")
    for group in groups:
        if shutil.disk_usage(root).used <= budget:
            return
        for path in group:
            if path.is_dir():
                shutil.rmtree(path)
            else:
                path.unlink()


def evict_sticky_downloads(root, budget):
    entries = []
    for pattern in STICKY_DOWNLOADS:
        for path in root.glob(pattern):
            if path.resolve() != path:
                continue
            files = [path] if path.is_file() else [Path(folder, name) for folder, _, names in os.walk(path) for name in names]
            stats = [file.lstat() for file in files]
            entries.append((max((entry.st_atime for entry in stats), default=0), sum(entry.st_size for entry in stats), path))
    kept = sum(size for _, size, _ in entries)
    for _, size, path in sorted(entries):
        if kept <= budget // 4 or shutil.disk_usage(root).used <= budget:
            return
        if path.is_dir():
            shutil.rmtree(path)
        else:
            path.unlink()
        kept -= size


def sticky_package_graph(messages, targets, artifact):
    targets = (targets,) if isinstance(targets, Path) else tuple(targets)
    active = build_artifacts(messages)
    directories = {
        path.parent for path in active if path.name == artifact and path.is_file()
        and path.parent.parent.parent in targets and path.parent.name in ("release", "ci-package")
        and path.resolve() == path
    }
    if len(directories) != 1:
        expected = " or ".join(str(target) for target in targets)
        raise ValueError(f"expected one built {artifact} under {expected} in {messages}")
    directory = directories.pop()
    target = directory.parent.parent
    return active, (target / directory.name, directory)


def prune_sticky(root, *, budget=20 * 2**30, package_messages=()):
    root = root.resolve()
    protected = set()
    if package_messages:
        app, verifier = package_messages
        graphs = (
            sticky_package_graph(app, (root / "target", root / "target-zigbuild"), "libardia_app_host.rlib"),
            sticky_package_graph(verifier, root / "core-rs-target", "ardia-update-verify"),
        )
        for active, trees in graphs:
            prune_package_profiles(active, trees, linux=True)
            protected.update(trees)
    package_bases = {profile.parent for profile in protected}
    cutoff = time.time() - STICKY_PRUNE_CUTOFF_SECONDS
    profiles = []
    for target in (root / "target", root / "target-zigbuild", root / "core-rs-target"):
        if not target.is_dir() or target.is_symlink():
            continue
        triples = [path for path in sticky_children(target)
                   if path in package_bases or any(part in path.name for part in ("-unknown-linux-", "-linux-android", "-pc-windows-"))]
        for base in [target, *triples]:
            if not base.is_dir():
                continue
            doc = base / "doc"
            if doc.is_dir() and not doc.is_symlink():
                shutil.rmtree(doc)
            for name in ("debug", "release", "ci-package", "mobile-ci"):
                profile = base / name
                if not profile.is_dir() or profile.is_symlink():
                    continue
                profiles.append(profile)
                for path in sticky_children(profile / "incremental"):
                    if path.is_dir() and path.stat().st_mtime < cutoff:
                        shutil.rmtree(path)
                for path in profile.glob("*.dSYM"):
                    if path.is_dir() and not path.is_symlink():
                        shutil.rmtree(path)
    inactive = [profile for profile in profiles if profile not in protected]
    if inactive:
        prune_stale_artifacts(set(), inactive, cutoff=cutoff)
    for profile in protected:
        prune_orphaned_build_units(profile, cutoff)
    if root.is_mount() and shutil.disk_usage(root).used > budget:
        print(f"==> trimming sticky disk to {budget / 2**30:.1f} GiB", flush=True)
        evict_sticky_downloads(root, budget)
        evict_sticky_entries(root, profiles, budget, protected)
        if shutil.disk_usage(root).used > budget:
            print("::warning::Sticky disk exceeds budget after eviction", flush=True)
    subprocess.run(["df", "-h", root], check=True, timeout=60)
    if profiles:
        subprocess.run(["du", "-h", "-d", "1", *profiles], check=True, timeout=bounded(COMMAND_TIMEOUT, "du"))
        for profile in profiles:
            report_build_sizes(profile / "build")


def orphan_executable(path, directory, live_hashes):
    match = HASHED_EXECUTABLE.fullmatch(path.name)
    if not match:
        return False
    if path.parent == directory / "deps":
        return live_hashes is not None and match[2] not in live_hashes
    unit = path.parent.parent
    if path.parent.name != "out" or match[2] != unit.name:
        return False
    if os.path.lexists(directory / ".fingerprint" / f"{unit.parent.name}-{unit.name}"):
        return False
    fingerprint = unit / "fingerprint"
    return not os.path.lexists(fingerprint) or (fingerprint.is_dir() and not any(fingerprint.iterdir()))


def prune_compiler_outputs(directory, package_artifacts=None, *, test_artifacts=None, macos=False, linux=False):
    if macos and not test_artifacts:
        return
    platform = "macOS" if macos else "Linux" if linux else "Windows"
    executable = "executables" if macos or linux else ".exe"
    promoted = {
        path.name: path for path in package_artifacts or ()
        if path.parent == directory and path.suffix in {".dll", ".lib", ".rlib", ".so", ".dylib"}
    }
    sizes = {suffix: 0 for suffix in (executable, ".dylib" if macos else ".so" if linux else ".dll", ".rlib", ".rmeta", "other")}
    reclaimed = 0
    folders = [directory / "deps", *directory.glob("build/*/*/out")]
    other = Counter()
    sidecars = Counter()
    inactive_exes = Counter()
    inactive_names = Counter()
    duplicates = 0
    promoted_bytes = 0
    strip_symbols = (
        not macos and test_artifacts and os.environ.get("CARGO_INCREMENTAL") == "0"
        and os.environ.get("CARGO_PROFILE_TEST_DEBUG") == "0"
    )
    active_exe_bytes = 0
    orphan_exe_bytes = 0
    fingerprints = directory / ".fingerprint"
    live_hashes = None
    if test_artifacts and fingerprints.is_dir() and fingerprints.resolve() == fingerprints:
        live_hashes = {path.name.rsplit("-", 1)[-1] for path in fingerprints.iterdir()}
        live_hashes.update(path.parent.parent.name for path in directory.glob("build/*/*/fingerprint/*.json"))
    if package_artifacts is not None or macos:
        folders.append(directory)
    for folder in folders:
        if not folder.is_dir() or folder.resolve() != folder:
            continue
        compiler_output = True
        test_unit = False
        if folder.name == "out":
            fingerprint = folder.parent / "fingerprint"
            if os.path.lexists(folder.parent / "run") or fingerprint.is_symlink() or folder in (test_artifacts or ()):
                continue
            compiler_output = fingerprint.is_dir()
            if compiler_output and any(fingerprint.glob("run-build-script-*")):
                continue
            test_unit = compiler_output and any(fingerprint.glob("test-*.json"))
            if macos and compiler_output and not test_unit:
                for unit in fingerprint.glob("bin-*.json"):
                    name = unit.stem.removeprefix("bin-")
                    copy = directory / name
                    original = folder / name.replace("-", "_")
                    if copy in test_artifacts or copy.suffix or copy.is_symlink() or original.is_symlink():
                        continue
                    if not (copy.is_file() and original.is_file() and os.access(original, os.X_OK) and os.access(copy, os.X_OK)):
                        continue
                    if original.samefile(copy) or filecmp.cmp(original, copy, shallow=False):
                        size = copy.stat().st_size
                        copy.unlink()
                        reclaimed += size
                        promoted_bytes += size
            if not compiler_output and not test_artifacts:
                continue
        with os.scandir(folder) as entries:
            for entry in entries:
                if not entry.is_file(follow_symlinks=False):
                    continue
                suffix = os.path.splitext(entry.name)[1]
                stat = entry.stat()
                size = stat.st_size
                if (macos or linux) and not suffix and stat.st_mode & 0o111:
                    suffix = executable
                if test_artifacts and suffix == executable:
                    path = Path(entry.path)
                    if path in test_artifacts:
                        active_exe_bytes += size
                    elif folder != directory and orphan_executable(path, directory, live_hashes):
                        os.unlink(entry.path)
                        reclaimed += size
                        orphan_exe_bytes += size
                        continue
                    elif compiler_output:
                        match = HASHED_EXECUTABLE.fullmatch(entry.name)
                        if test_unit and not match:
                            original = folder / f"{path.stem}-{folder.parent.name}{path.suffix}"
                            if original.is_file() and not original.is_symlink() and (
                                original.samefile(path) or filecmp.cmp(original, path, shallow=False)
                            ):
                                path.unlink()
                                reclaimed += size
                                duplicates += size
                                continue
                        inactive_names[match[1] if match else entry.name] += size
                        inactive_exes["hashed" if match else "unhashed"] += size
                if not compiler_output:
                    continue
                if strip_symbols and suffix in {".pdb", ".ilk", ".exp"}:
                    exe = Path(entry.path).with_suffix(".exe")
                    if exe in test_artifacts and HASHED_EXECUTABLE.fullmatch(exe.name):
                        os.unlink(entry.path)
                        sidecars[suffix] += size
                        reclaimed += size
                        continue
                if folder != directory and entry.name in promoted:
                    path = promoted[entry.name]
                    if path.is_file() and (path.samefile(entry.path) or filecmp.cmp(path, entry.path, shallow=False)):
                        path.unlink()
                        reclaimed += size
                        del promoted[entry.name]
                if entry.name.endswith((".d", ".rcgu.o", ".rcgu.obj")) and not (macos and Path(entry.path) in test_artifacts):
                    os.unlink(entry.path)
                    reclaimed += size
                elif suffix in sizes:
                    sizes[suffix] += size
                else:
                    other[suffix or "(no extension)"] += size
                    sizes["other"] += size
    retained = ", ".join(f"{suffix} {size / 2**20:.1f} MiB" for suffix, size in sizes.items())
    print(f"==> {platform} compiler outputs in {directory}: pruned {reclaimed / 2**20:.1f} MiB, retained {retained}", flush=True)
    for label, counts in (
        ("retained other", other), ("removed test sidecars", sidecars), (f"retained inactive {executable}", inactive_exes),
        ("largest inactive binaries", inactive_names),
    ):
        if counts:
            top = ", ".join(f"{ext} {size / 2**20:.1f} MiB" for ext, size in counts.most_common(8))
            print(f"==> {platform} {label}: {top}", flush=True)
    if promoted_bytes:
        print(f"==> {platform} removed {promoted_bytes / 2**20:.1f} MiB of duplicate promoted binaries", flush=True)
    if test_artifacts:
        print(f"==> {platform} {executable}: {active_exe_bytes / 2**20:.1f} MiB active, "
              f"{orphan_exe_bytes / 2**20:.1f} MiB orphaned and removed, "
              f"{duplicates / 2**20:.1f} MiB duplicate test copies removed", flush=True)


def collect_artifacts(message, active):
    if message.get("reason") == "compiler-artifact":
        active.update(Path(name) for name in message.get("filenames", ()))
        if message.get("executable"):
            active.add(Path(message["executable"]))
    elif message.get("reason") == "build-script-executed" and message.get("out_dir"):
        active.add(Path(message["out_dir"]))


def build_artifacts(messages):
    active = set()
    with messages.open(encoding="utf-8") as stream:
        for line in stream:
            message = json.loads(line)
            if message["reason"] == "build-finished" and message["success"]:
                return active
            collect_artifacts(message, active)
    raise ValueError("missing successful Cargo build")


def prune_bundle(messages):
    active = build_artifacts(messages)
    debug = target_root() / "debug"
    if not any(path in active and path.is_file() for path in (debug / "ardia", debug / "ardia.exe")):
        raise ValueError("missing built Ardia executable")
    prune_stale_artifacts(active, complete_graph=True)
    prune_compiler_outputs(debug, active, test_artifacts=active, macos=True)
    shutil.rmtree(target_root() / "macos-incremental", ignore_errors=True)


def prune_release(messages, target_dir, profile):
    active = build_artifacts(messages)
    root = Path(target_dir).resolve()
    profile_dir = (root / profile).resolve()
    if not (profile_dir / "ardia" in active and (profile_dir / "ardia").is_file()):
        raise ValueError("missing built Ardia release executable")
    directories = []
    for candidate in (root / "release", profile_dir):
        resolved = candidate.resolve()
        if resolved.is_dir() and resolved not in directories:
            directories.append(resolved)
    prune_stale_artifacts(active, directories, complete_graph=True)


def prune_package(messages, target, profile):
    root = target_root()
    prune_package_profiles(build_artifacts(messages), (root / profile, root / target / profile))


def prune_package_profiles(active, trees, *, linux=False):
    prune_stale_artifacts(active, trees, complete_graph=True)
    for tree in trees:
        prune_compiler_outputs(tree, active, linux=linux)


def cargo_test_command(flags, *options, focused_macos=False, focused=False):
    return ["cargo", "test", "--locked", *options, *cargo_profile_flags(focused=focused or focused_macos), *flags]


def read_lines(stream, lines):
    end = None
    try:
        with stream:
            for line in stream:
                lines.put(line)
    except BaseException as error:
        end = error
    lines.put(end)


def timed_lines(stream):
    lines = queue.SimpleQueue()
    threading.Thread(target=read_lines, args=(stream, lines), daemon=True).start()
    while True:
        try:
            line = lines.get(timeout=SIGNAL_CHECK_SECONDS)
        except queue.Empty:
            continue
        if line is None:
            return
        if isinstance(line, BaseException):
            raise line
        yield line


@contextmanager
def interrupts_held():
    previous = signal.getsignal(signal.SIGINT)
    if threading.current_thread() is not threading.main_thread() or not callable(previous):
        yield
        return
    held = []
    signal.signal(signal.SIGINT, lambda *interrupt: held.append(interrupt))
    try:
        yield
    finally:
        signal.signal(signal.SIGINT, previous)
        if held:
            previous(*held[0])


def stream_cargo(command, consume, cancelled):
    limit = bounded(COMMAND_TIMEOUT, "cargo")
    output = []
    expired = threading.Event()
    process = None

    def timeout():
        expired.set()
        kill_test_tree(process)

    timer = threading.Timer(limit, timeout)
    try:
        with interrupts_held():
            process = subprocess.Popen(command, stdout=subprocess.PIPE, start_new_session=True, **UTF8_OUTPUT)
            with ACTIVE_PROCESSES_LOCK:
                ACTIVE_PROCESSES.add(process)
            timer.start()
        if cancelled is not None and cancelled.is_set():
            raise CancelledError()
        for line in timed_lines(process.stdout):
            output.append(line)
            consume(line)
        code = process.wait(timeout=limit)
        if expired.is_set():
            raise subprocess.TimeoutExpired(command, limit, output="".join(output))
        if code:
            if cancelled is None or not cancelled.is_set():
                print("".join(output), end="", flush=True)
            raise subprocess.CalledProcessError(code, command)
    finally:
        timer.cancel()
        join_thread(timer)
        if process is not None:
            with ACTIVE_PROCESSES_LOCK:
                ACTIVE_PROCESSES.discard(process)
            if process.poll() is None:
                kill_test_tree(process)


BIN_EXE_KINDS = frozenset(("test", "bench"))


def workspace_bins(workspace):
    bins = {}
    for name, package in workspace.items():
        linked = {
            target["name"] for target in package["targets"]
            if "bin" in target["kind"] and not target.get("required-features")
        }
        if linked:
            bins[name] = linked
    return bins


class BinaryGate:
    def __init__(self, package_bins, deliver):
        self.unlinked = {package: set(names) for package, names in package_bins.items() if names}
        self.held = []
        self.deliver = deliver

    def executable(self, pair, unit, kinds):
        if BIN_EXE_KINDS.intersection(kinds) and pair[0] in self.unlinked:
            self.held.append((pair, unit, kinds))
        else:
            self.deliver(pair, unit, kinds)

    def binary(self, package, name):
        names = self.unlinked.get(package)
        if names is None:
            return
        names.discard(name)
        if names:
            return
        del self.unlinked[package]
        ready = [item for item in self.held if item[0][0] == package]
        self.held = [item for item in self.held if item[0][0] != package]
        for item in ready:
            self.deliver(*item)

    def finish(self):
        self.unlinked.clear()
        ready, self.held = self.held, []
        for item in ready:
            self.deliver(*item)


def build_all_tests(
    flags,
    expected_harnesses=(),
    *,
    require_translate_shim=False,
    runtime=None,
    runtime_packages=None,
    active_executables=None,
    active_artifacts=None,
    target_flags=("--lib", "--bins", "--tests"),
    manifest_names=None,
    on_executable=None,
    cancelled=None,
    package_bins=None,
    focused_macos=False,
    focused=False,
):
    command = [
        *cargo_test_command(
            flags, "--no-run", "--message-format=json-render-diagnostics", focused=focused or focused_macos,
        ),
        *target_flags,
    ]
    print("+", *(str(part) for part in command[:14]), flush=True)
    workspace = None
    if on_executable is not None and package_bins is None:
        workspace = workspace_packages()
        package_bins = workspace_bins(workspace)
    if manifest_names is None:
        manifest_names = workspace_manifest_names(workspace)
    gate = None if on_executable is None else BinaryGate(package_bins, on_executable)
    harnesses = {}
    standard = []
    translate_builds = []

    def consume(line):
        try:
            message = json.loads(line)
        except ValueError:
            return
        reason = message.get("reason")
        if reason == "compiler-artifact" and message.get("executable") and active_executables is not None:
            active_executables.add(Path(message["executable"]))
        if active_artifacts is not None:
            collect_artifacts(message, active_artifacts)
        if runtime is not None and is_local_package(message.get("package_id", "")):
            if reason == "build-script-executed" and message.get("out_dir"):
                runtime.add(Path(message["out_dir"]))
            elif reason == "compiler-artifact":
                libraries = []
                if "proc-macro" not in (message.get("target") or {}).get("kind", ()):
                    libraries = [Path(name) for name in message.get("filenames", ()) if name.lower().endswith((".dll", ".so"))]
                if libraries or message.get("executable"):
                    manifest_path = message.get("manifest_path")
                    pkg = manifest_names.get(Path(manifest_path).resolve()) if manifest_path else None
                    selected = runtime_packages is None or pkg in runtime_packages
                    runtime.update(path for path in libraries if selected or path.suffix.lower() == ".dll")
                    if selected and message.get("executable"):
                        runtime.add(Path(message["executable"]))
        if reason == "build-script-executed":
            package_id = message.get("package_id", "").replace("\\", "/")
            if "/app#" in package_id or "#app@" in package_id:
                translate_builds.append(message)
        elif reason == "compiler-artifact" and message.get("executable"):
            profile = message.get("profile") or {}
            target = message.get("target") or {}
            kinds = tuple(target.get("kind", ()))
            if not profile.get("test"):
                if gate is not None and "bin" in kinds:
                    manifest_path = message.get("manifest_path")
                    pkg_name = manifest_names.get(Path(manifest_path).resolve()) if manifest_path else None
                    if pkg_name:
                        gate.binary(pkg_name, target["name"])
                return
            manifest = Path(message["manifest_path"]).resolve()
            pkg_name = manifest_names.get(manifest)
            if not pkg_name:
                return
            exe = Path(message["executable"])
            if "test" in kinds:
                harnesses[(pkg_name, target["name"])] = (exe, manifest.parent)
            standard.append((pkg_name, target["name"], kinds, exe, manifest.parent))
            if gate is not None:
                gate.executable((pkg_name, target["name"]), (exe, manifest.parent), kinds)

    if gate is None:
        for line in capture(command).splitlines():
            consume(line)
    else:
        stream_cargo(command, consume, cancelled)
        gate.finish()
    if require_translate_shim:
        if not translate_builds or any("translate_shim" not in build.get("cfgs", ()) for build in translate_builds):
            raise ValueError("app must build and link the translation shim on macOS")
        if any("popover_shim" not in build.get("cfgs", ()) for build in translate_builds):
            raise ValueError("app must build and link the native popovers on macOS")
    missing = [pair for pair in expected_harnesses if pair not in harnesses]
    if missing:
        raise ValueError(f"compiled test build omitted harness binary: {missing}")
    return harnesses, standard


def taskkill_trees(processes):
    pids = [part for process in processes for part in ("/PID", str(process.pid))]
    subprocess.run(["taskkill", *pids, "/T", "/F"], check=True, timeout=10, stdout=subprocess.DEVNULL)


def kill_test_tree(process):
    if os.name == "nt":
        try:
            if process.poll() is None:
                taskkill_trees([process])
        except (OSError, subprocess.SubprocessError):
            process.kill()
    else:
        try:
            os.killpg(process.pid, signal.SIGKILL)
        except (ProcessLookupError, PermissionError):
            pass
    process.wait(timeout=10)


ACTIVE_PROCESSES_LOCK = threading.Lock()
ACTIVE_PROCESSES = set()
RUNNING = {}
WINDOWS_PROCESS_TABLE = (
    "Get-CimInstance Win32_Process | ForEach-Object "
    "{ \"$($_.ProcessId)`t$($_.ParentProcessId)`t$($_.Name) $($_.CommandLine)\" }"
)


def contain_windows_shard():
    import ctypes
    from ctypes import wintypes

    class JobLimits(ctypes.Structure):
        _fields_ = [
            ("process_time", ctypes.c_int64), ("job_time", ctypes.c_int64), ("flags", ctypes.c_uint32),
            ("min_working_set", ctypes.c_size_t), ("max_working_set", ctypes.c_size_t),
            ("processes", ctypes.c_uint32), ("affinity", ctypes.c_size_t),
            ("priority", ctypes.c_uint32), ("scheduling", ctypes.c_uint32),
            ("io_counters", ctypes.c_uint64 * 6), ("memory_limits_and_peaks", ctypes.c_size_t * 4),
        ]

    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    handle = wintypes.HANDLE
    kernel.CreateJobObjectW.argtypes = [ctypes.c_void_p, wintypes.LPCWSTR]
    kernel.CreateJobObjectW.restype = handle
    kernel.SetInformationJobObject.argtypes = [handle, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD]
    kernel.AssignProcessToJobObject.argtypes = [handle, handle]
    kernel.GetCurrentProcess.restype = handle
    kernel.CloseHandle.argtypes = [handle]
    job = kernel.CreateJobObjectW(None, None)
    if not job:
        raise ctypes.WinError(ctypes.get_last_error())
    kill_on_job_close = 0x2000
    extended_limit_information = 9
    limits = JobLimits(flags=kill_on_job_close)
    configured = kernel.SetInformationJobObject(job, extended_limit_information, ctypes.byref(limits), ctypes.sizeof(limits))
    if not configured or not kernel.AssignProcessToJobObject(job, kernel.GetCurrentProcess()):
        error = ctypes.WinError(ctypes.get_last_error())
        kernel.CloseHandle(job)
        raise error


def deadline_diagnostics():
    print("HARD DEADLINE: dumping GPUI workers and stopping active processes", file=sys.stderr, flush=True)
    faulthandler.dump_traceback()
    with ACTIVE_PROCESSES_LOCK:
        running = list(RUNNING.values())
        active = list(ACTIVE_PROCESSES)
    for line in heartbeat_lines(running, time.monotonic(), 0):
        print(line, file=sys.stderr, flush=True)
    print(describe_process_tree(os.getpid()), file=sys.stderr, flush=True)
    for process in active:
        threading.Thread(target=kill_test_tree, args=(process,), daemon=True).start()
    sys.stdout.flush()
    sys.stderr.flush()


def arm_watchdog(deadline):
    if deadline.end is None:
        return
    remaining = deadline.remaining(deadline.seconds)
    for delay, callback in ((remaining + 30, lambda: os._exit(124)), (remaining + 10, deadline_diagnostics)):
        timer = threading.Timer(delay, callback)
        timer.daemon = True
        timer.start()


def read_log(log):
    log.flush()
    size = os.fstat(log.fileno()).st_size
    log.seek(0)
    return log.read(size).decode(**UTF8_OUTPUT)


def process_table():
    if os.name == "nt":
        command, separator = ["powershell", "-NoProfile", "-NonInteractive", "-Command", WINDOWS_PROCESS_TABLE], "\t"
    else:
        command, separator = ["ps", "-A", "-o", "pid=,ppid=,etime=,command="], None
    with tempfile.TemporaryFile() as log:
        subprocess.run(command, stdout=log, stderr=subprocess.DEVNULL, timeout=10, check=True)
        output = read_log(log)
    rows = []
    for line in output.splitlines():
        parts = line.strip().split(separator, 2)
        if len(parts) == 3 and parts[0].isdigit() and parts[1].isdigit():
            rows.append((int(parts[0]), int(parts[1]), parts[2].strip()))
    return rows


def process_tree_lines(rows, root):
    described = {pid: text for pid, _, text in rows}
    children = {}
    for pid, parent, _ in rows:
        if pid != parent:
            children.setdefault(parent, []).append(pid)
    lines, stack, seen = [], [(root, 0)], set()
    while stack:
        pid, depth = stack.pop()
        if pid in seen:
            continue
        seen.add(pid)
        lines.append(f"{'  ' * depth}{pid} {described.get(pid, '(not listed)')}")
        stack.extend((child, depth + 1) for child in sorted(children.get(pid, ()), reverse=True))
    return lines


def describe_process_tree(pid):
    try:
        rows = process_table()
    except (OSError, subprocess.SubprocessError) as error:
        return f"Could not list the processes under {pid}: {error}"
    return "\n".join([f"Process tree under {pid}:", *process_tree_lines(rows, pid)])


def unfinished_tests(output):
    pending = []
    for line in output.splitlines():
        finished = LIBTEST_OUTCOME.match(line)
        started = LIBTEST_STARTED.match(line)
        if finished:
            pending = [name for name in pending if name != finished.group(1)]
        elif started:
            pending.append(started.group(1))
        elif pending and LIBTEST_LATE_OUTCOME.match(line):
            pending.pop()
    return list(dict.fromkeys(pending))


def load_known_issues(path=Path(__file__).with_name("known-issues.json")):
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except OSError as error:
        print(f"Could not read the known issues: {error}", flush=True)
        return {}


def known_issue_notices(output="", *, hung=()):
    failed = {name for name, outcome in LIBTEST_OUTCOME.findall(output) if outcome == "FAILED"}
    failed.update(LIBTEST_FAILURE.findall(output), hung)
    leaves = {name.rsplit("::", 1)[-1] for name in failed}
    prefix = "::notice::" if os.environ.get("CI") else ""
    return [
        f"{prefix}KNOWN ISSUE #{issue}: {failure} has failed before, see {ISSUES_URL}/{issue}"
        for issue, known in load_known_issues().items()
        for failure in [
            *(name for name in known.get("tests", ()) if name in leaves),
            *(text for text in known.get("output", ()) if text in output),
        ]
    ]


class TestFailed(ValueError):
    pass


class TestStopped(ValueError):
    pass


def was_stopped(returncode, cancelled):
    return cancelled is not None and cancelled.is_set() and (returncode or 0) < 0


def causes(errors):
    return [error for error in errors if not isinstance(error, TestStopped)] or errors


def failure_message(error):
    return "\n".join([f"GPUI tests: {error}", *known_issue_notices(str(error))])


def heartbeat_lines(running, now, interval):
    return [
        f"... still running after {now - started:.0f}s: {label}"
        for label, started in sorted(running, key=lambda item: item[1])
        if now - started >= interval
    ]


@contextmanager
def heartbeat(interval=HEARTBEAT_SECONDS, clock=time.monotonic):
    stop = threading.Event()

    def beat():
        try:
            while not stop.wait(interval):
                with ACTIVE_PROCESSES_LOCK:
                    running = list(RUNNING.values())
                for line in heartbeat_lines(running, clock(), interval):
                    print(line, flush=True)
        except Exception:
            sys.excepthook(*sys.exc_info())

    with WorkerPool(max_workers=1, thread_name_prefix="test-runner-heartbeat") as pool:
        try:
            pool.submit(beat)
            yield
        finally:
            stop.set()


def stop_active_processes():
    with ACTIVE_PROCESSES_LOCK:
        active = list(ACTIVE_PROCESSES)
    if os.name == "nt" and len(active) > 1:
        try:
            taskkill_trees(active)
        except (OSError, subprocess.SubprocessError):
            pass
    for process in active:
        try:
            kill_test_tree(process)
        except (OSError, subprocess.SubprocessError):
            pass


class WorkerPool(ThreadPoolExecutor):
    def __init__(self, **options):
        super().__init__(**options)
        self.jobs = []

    def submit(self, task, /, *args, **options):
        with interrupts_held():
            job = super().submit(task, *args, **options)
            self.jobs.append(job)
        return job

    def cancel(self):
        self.shutdown(wait=False, cancel_futures=True)

    def wait_for_jobs(self, *, stopping=False):
        while running := [job for job in self.jobs if not job.done()]:
            if stopping:
                stop_active_processes()
            concurrent.futures.wait(running, timeout=SIGNAL_CHECK_SECONDS)

    def stop(self):
        self.cancel()
        self.wait_for_jobs(stopping=True)

    def __exit__(self, kind, error, trace):
        try:
            if kind is KeyboardInterrupt:
                self.stop()
            elif kind is not None:
                self.cancel()
            self.wait_for_jobs()
        except KeyboardInterrupt:
            self.stop()
            raise
        finally:
            super().__exit__(kind, error, trace)


@contextmanager
def tracked_child(command, label, **options):
    group = {"creationflags": subprocess.CREATE_NEW_PROCESS_GROUP} if os.name == "nt" else {"start_new_session": True}
    process = None
    try:
        with interrupts_held():
            process = subprocess.Popen(command, **options, **group)
            with ACTIVE_PROCESSES_LOCK:
                ACTIVE_PROCESSES.add(process)
                RUNNING[process] = (label, time.monotonic())
        yield process
    finally:
        try:
            if process is not None and process.poll() is None:
                kill_test_tree(process)
        finally:
            with ACTIVE_PROCESSES_LOCK:
                ACTIVE_PROCESSES.discard(process)
                RUNNING.pop(process, None)


def read_as_root(budget, *command):
    if not budget.remaining(1):
        return None
    try:
        with tempfile.TemporaryFile() as shown:
            process = subprocess.Popen(
                ["sudo", "-n", *map(str, command)],
                stdin=subprocess.DEVNULL, stdout=shown, stderr=subprocess.DEVNULL,
            )
            try:
                process.wait(timeout=budget.remaining(GPU_RESET_BUDGET))
            except subprocess.TimeoutExpired:
                with suppress(OSError):
                    process.kill()
                return None
            return read_log(shown)
    except OSError:
        return ""


def gpu_reset_budget():
    return Deadline(TEST_DEADLINE.remaining(GPU_RESET_BUDGET), clock=TEST_DEADLINE.clock)


def recent_gpu_resets(budget):
    found = read_as_root(budget, "find", GPU_RESET_REPORTS, "-name", "*.gpuRestart", "-mmin", "-2")
    return set((found or "").splitlines())


def gpu_resets(earlier):
    budget = gpu_reset_budget()
    wait = Deadline(budget.remaining(GPU_RESET_WAIT), clock=budget.clock)
    while not (reports := recent_gpu_resets(budget) - earlier) and (pause := wait.remaining(SIGNAL_CHECK_SECONDS)):
        time.sleep(pause)
    told = []
    for path in sorted(reports):
        report = read_as_root(budget, "cat", path)
        rows = [line for line in (report or "").splitlines() if line.startswith(GPU_RESET_FACTS)]
        missing = "not read: no time left" if report is None else "unreadable"
        told.append("\n".join([f"GPU reset {Path(path).name}", *(rows or [missing])]))
    return "\n".join(told) or f"no new GPU reset report from macOS within {wait.seconds:.0f} s"


CRASH_DUMPS_KEY = r"SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps"
CRASH_DEBUGGER = Path("C:/Program Files (x86)/Windows Kits/10/Debuggers/x64/cdb.exe")
CRASH_DEBUGGER_TIMEOUT = 60
CRASH_DUMP_BYTES = 64 << 20
CRASH_ROWS = 120
CRASH_COMMANDS = ".exr -1;.ecxr;r rip;kn 40;.echo other threads;~*r rip;~*kn 10;lm o;q"
CRASH_FRAME = re.compile(r"^([0-9a-f]{2}) [0-9a-f`]+ ([0-9a-f`]+)\s+(\S.*)$")
CRASH_CODES_BELOW_ERRORS = (0x80000003, 0x40000015)
RUST_NAME_PART = re.compile(r"s[0-9A-Za-z]*_(?=\d)|[BGL][0-9A-Za-z]*_|K(?:Re|[a-z]n?)[0-9a-f]*_|(\d+)_?")
crash_dumps = None


@contextmanager
def keep_crash_dumps():
    global crash_dumps
    if sys.platform != "win32" or os.environ.get("GITHUB_ACTIONS") != "true":
        yield
        return
    import ctypes
    import winreg
    no_crash_reports = 2
    folder = Path(tempfile.mkdtemp(prefix="gpui-crash-dumps-", dir=os.environ.get("RUNNER_TEMP")))
    access = winreg.KEY_SET_VALUE | winreg.KEY_WOW64_64KEY
    values = {"DumpFolder": (winreg.REG_EXPAND_SZ, str(folder)), "DumpType": (winreg.REG_DWORD, 1), "DumpCount": (winreg.REG_DWORD, 10)}
    try:
        with winreg.CreateKeyEx(winreg.HKEY_LOCAL_MACHINE, CRASH_DUMPS_KEY, access=access) as key:
            for name, (kind, value) in values.items():
                winreg.SetValueEx(key, name, 0, kind, value)
        ctypes.windll.kernel32.SetErrorMode(ctypes.windll.kernel32.GetErrorMode() & ~no_crash_reports)
        crash_dumps = folder
        yield
    finally:
        crash_dumps = None
        with suppress(OSError), winreg.CreateKeyEx(winreg.HKEY_LOCAL_MACHINE, CRASH_DUMPS_KEY, access=access) as key:
            for name in values:
                with suppress(OSError):
                    winreg.DeleteValue(key, name)
        shutil.rmtree(folder, ignore_errors=True)


def readable_name(name):
    if not name.startswith("_R"):
        return name
    parts, at = [], 2
    while at < len(name):
        if name[at] == "A":
            return name
        found = RUST_NAME_PART.match(name, at)
        at = found.end() if found else at + 1
        if found and found[1]:
            parts.append(name[at:at + int(found[1])])
            at += int(found[1])
    return "::".join(filter(None, parts)) or name


def program_symbols(exe):
    data = Path(exe).read_bytes()

    def number(at, size):
        return int.from_bytes(data[at:at + size], "little")

    header = number(0x3C, 4) + 4
    sections, table, count, optional = number(header + 2, 2), number(header + 8, 4), number(header + 12, 4), number(header + 16, 2)
    starts = [number(header + 20 + optional + 40 * index + 12, 4) for index in range(sections)]
    names = table + 18 * count
    symbols, index = [], 0
    while table and index < count:
        at = table + 18 * index
        index += 1 + data[at + 17]
        section = number(at + 12, 2)
        if not 1 <= section <= sections:
            continue
        name = at if number(at, 4) else names + number(at + 4, 4)
        end = data.find(b"\0", name, at + 8 if name == at else len(data))
        symbols.append((starts[section - 1] + number(at + 8, 4), data[name:end if end >= 0 else at + 8].decode(**UTF8_OUTPUT)))
    return sorted(symbols)


def crash_rows(said, symbols, module):
    def number(text):
        return int(text.replace("`", ""), 16)

    base = re.search(rf"^([0-9a-f`]+) [0-9a-f`]+\s+{re.escape(module)}\s", said, re.MULTILINE)
    crashed, _, others = said.partition("\nother threads")
    rip = re.search(r"\brip=([0-9a-f]+)", crashed)
    address, rows = number(rip[1]) if rip else None, []
    starts = iter(re.findall(r"\brip=([0-9a-f]+)", others))
    for line in said[max(0, said.find("ExceptionAddress:")):].splitlines():
        if re.match(r"^\s*(?:ExceptionCode|Subcode|Parameter\[\d\]):", line):
            rows.append(line.strip())
        elif line.startswith("other threads"):
            rows.append(line)
        elif re.match(r"^[.#\s]*\d+\s+Id: ", line):
            rows.append(line.split(" Suspend:")[0].strip())
            address = number(next(starts, "0"))
        elif frame := CRASH_FRAME.match(line):
            number_of_frame, returns_to, place = frame.groups()
            offset = address - number(base[1]) if base and address is not None else -1
            at = bisect.bisect_right(symbols, (offset - (number_of_frame != "00"), "\U0010ffff")) - 1
            if place.startswith((f"{module}!", f"{module}+")) and offset >= 0 and at >= 0:
                place = f"{readable_name(symbols[at][1])[:160]}+{offset - symbols[at][0]:#x}"
            rows.append(f"{number_of_frame} {place[:200]}")
            address = number(returns_to)
    return rows[:CRASH_ROWS]


def crash_stack(exe, pid, code):
    if crash_dumps is None or not code or code & 0xC0000000 != 0xC0000000 and code not in CRASH_CODES_BELOW_ERRORS:
        return ""
    exe = Path(exe)
    dump = crash_dumps / f"{exe.name}.{pid}.dmp"
    try:
        if dump.stat().st_size > CRASH_DUMP_BYTES:
            raise ValueError(f"the dump has {dump.stat().st_size} bytes")
        said = subprocess.run(
            [str(CRASH_DEBUGGER), "-z", str(dump), "-c", CRASH_COMMANDS],
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, check=True,
            timeout=TEST_DEADLINE.remaining(CRASH_DEBUGGER_TIMEOUT), **UTF8_OUTPUT,
        ).stdout
        rows = crash_rows(said, program_symbols(exe), exe.stem.replace("-", "_"))
        found = "\n".join(rows) or "the debugger named no function"
    except (MemoryError, OSError, ValueError, IndexError, subprocess.SubprocessError) as error:
        found = f"its stack can't be read: {error}"
    finally:
        with suppress(OSError):
            dump.unlink()
    return f"\nCRASHED with {code:#010x}, {exe.name} ({pid}):\n{found}\n"


def run_logged(command, *, cwd, env, timeout, label, capture_output=True, cancelled=None):
    looks_for_resets = sys.platform == "darwin" and bool(os.environ.get("CI"))
    earlier_resets = recent_gpu_resets(gpu_reset_budget()) if looks_for_resets else set()
    limit = bounded(timeout, label)
    print(f"==> start {label}", flush=True)
    with tempfile.TemporaryFile() if capture_output else nullcontext() as log, tracked_child(
        command, label, cwd=cwd, env=env, stdout=log, stderr=subprocess.STDOUT if capture_output else None,
    ) as process:
        if cancelled is not None and cancelled.is_set():
            kill_test_tree(process)
            return process.returncode, ""
        try:
            code = process.wait(timeout=limit)
        except (subprocess.TimeoutExpired, KeyboardInterrupt) as error:
            if isinstance(error, subprocess.TimeoutExpired):
                cause = " (the test deadline)" if limit < timeout else ""
                print(f"TIMEOUT after {limit:.0f}s{cause}: {label} ({process.pid}): {' '.join(command)}", flush=True)
                print(describe_process_tree(process.pid), flush=True)
            try:
                kill_test_tree(process)
            except (OSError, subprocess.SubprocessError) as cleanup_error:
                print(f"Failed to stop {label}: {cleanup_error}", flush=True)
            if log is not None:
                output = read_log(log)
                hung = unfinished_tests(output)
                if hung and isinstance(error, subprocess.TimeoutExpired):
                    print(f"TIMEOUT: {label} hung in {', '.join(hung)}", flush=True)
                if isinstance(error, subprocess.TimeoutExpired):
                    for notice in known_issue_notices(output, hung=hung):
                        print(notice, flush=True)
                print(f"Output from {label} ({process.pid}):\n{output}", flush=True)
            raise
        crash = crash_stack(command[0], process.pid, code)
        if log is None:
            print(crash, end="", flush=True)
            return code, ""
        output = read_log(log) + crash
        if code and GPU_HANG in output and looks_for_resets:
            output += f"\n{gpu_resets(earlier_resets)}\n"
        return code, output


DID_NOTHING = re.compile(r"^(?:[\w-]+: )?(?:skipped\b|skipping\b|[\w-]+ rendered nothing\b).*$", re.MULTILINE)
IDLE_HARNESSES = {"framework_load": "#13277"}
ISSUES_URL = "https://github.com/ardia-browser/ardia/issues"
GOLDEN_IMAGES = ("ui", "shots")


def golden_images_env():
    out = Path(os.environ.get("RUNNER_TEMP") or tempfile.gettempdir()) / "ui-goldens"
    fonts = REPO / "third_party/gpui/gpui_linux/src/linux/test-fonts.conf"
    return {"ARDIA_GOLDENS": "check", "ARDIA_GOLDENS_OUT": str(out), "FONTCONFIG_FILE": str(fonts)}


def linux_harnesses(packages, *, run_harnesses=False, run_visual=False):
    return [
        pair for pair in LINUX_HARNESSES
        if pair[0] in packages and (run_visual if pair == GOLDEN_IMAGES else run_harnesses)
    ]


def run_harness_binary(exe, manifest_dir, selector=None, *, xvfb_display=None, capture_output=False, env_extra=None, cancelled=None):
    env = os.environ.copy()
    env["CARGO_MANIFEST_DIR"] = str(manifest_dir)
    env.update(env_extra or {})
    command = [str(exe)]
    if selector is not None:
        command.append(selector)
    parts = [env_extra[name] for name, _ in MACOS_HARNESS_PARTS.values() if name in (env_extra or {})]
    label = " ".join(["harness", selector or exe.name, *parts])
    if xvfb_display is not None:
        env["GPUI_ATTACHED_REQUIRE_DISPLAY"] = "1"
        command = ["xvfb-run", "-n", str(xvfb_display), "-s", "-screen 0 1280x1024x24 -noreset", *command]
    if not capture_output:
        print("+", *command, flush=True)
    started = time.monotonic()
    returncode, output = run_logged(
        command, cwd=manifest_dir, env=env, timeout=HARNESS_TIMEOUT,
        label=label, capture_output=capture_output, cancelled=cancelled,
    )
    print(f"==> {label} ended after {time.monotonic() - started:.1f}s", flush=True)
    if was_stopped(returncode, cancelled):
        raise TestStopped(f"{label} was stopped")
    if returncode != 0:
        raise TestFailed(f"{label} failed (exit {returncode}):\n{output}")
    if os.environ.get("CI") and (hint := DID_NOTHING.search(output or "")):
        issue = IDLE_HARNESSES.get(exe.name.split("-")[0].removesuffix(".exe"))
        if issue is None:
            raise TestFailed(f"{label} passed without testing anything: {hint.group(0)}")
        print(f"::warning::{label} tested nothing ({issue}): {hint.group(0)}", flush=True)
    return f"+ {' '.join(command)}\n{output}" if capture_output else ""


TOML_HELPER = (
    "import json, sys, tomllib; "
    "json.dump(tomllib.loads(sys.stdin.buffer.read().decode()), sys.stdout, default=str)"
)
TOML_CMD = None


def resolve_tomllib_cmd():
    global TOML_CMD
    if TOML_CMD is not None:
        return TOML_CMD
    seen = set()
    candidates = []
    for name in (
        sys.executable,
        "python3",
        "python3.14",
        "python3.13",
        "python3.12",
        "python3.11",
        "/opt/homebrew/bin/python3",
        "/usr/local/bin/python3",
    ):
        exe = name if name and os.path.sep in name and os.access(name, os.X_OK) else shutil.which(name)
        if exe and exe not in seen:
            seen.add(exe)
            candidates.append([exe, "-I", "-c", TOML_HELPER])
    if uv := shutil.which("uv"):
        candidates.append([
            uv, "run", "--no-project", "--offline", "--python", ">=3.11",
            "python", "-I", "-c", TOML_HELPER,
        ])
    for cmd in candidates:
        try:
            probe = subprocess.run(
                cmd, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                timeout=bounded(15, "tomllib probe"),
            )
        except OSError:
            continue
        if probe.returncode == 0:
            TOML_CMD = cmd
            return cmd
    raise ValueError("parsing Cargo.toml requires Python 3.11+ (tomllib)")


def parse_manifest(text):
    if tomllib is not None:
        return tomllib.loads(text)
    with tempfile.TemporaryFile() as source, tempfile.TemporaryFile() as output, tempfile.TemporaryFile() as errors:
        source.write(text.encode())
        source.seek(0)
        result = subprocess.run(
            resolve_tomllib_cmd(), stdin=source, stdout=output, stderr=errors,
            timeout=bounded(15, "tomllib"),
        )
        if result.returncode != 0:
            raise ValueError(f"failed to parse Cargo.toml via tomllib: {read_log(errors).strip()}")
        return json.loads(read_log(output))


def parse_toml_test_entries(text):
    return parse_manifest(text).get("test", [])


def package_dir(package, root=REPO):
    vendored = root / "third_party" / "gpui" / package
    return vendored if vendored.is_dir() else root / "crates" / package


def manifest_custom_harnesses(package, root=REPO):
    manifest = package_dir(package, root) / "Cargo.toml"
    if not manifest.exists():
        return set()
    return {
        entry["name"]
        for entry in parse_toml_test_entries(manifest.read_text(encoding="utf-8"))
        if entry.get("harness") is False and "name" in entry
    }


INLINE_MOD_DECL = re.compile(r'mod(?<!\wmod)\s+([A-Za-z0-9_]+)\s*\{')


def brace_body(text, open_pos):
    return text[open_pos:planner_cfg_helpers().brace_end(text, open_pos)]


def find_in_code(pattern, text):
    skip_rust_non_code = planner_cfg_helpers().skip_rust_non_code
    code = 0
    for match in pattern.finditer(text):
        while (token := QUOTE_TOKEN.search(text, code, match.start())):
            code = skip_rust_non_code(text, token.start()) or token.end()
        if code <= match.start():
            yield match


def inline_mod_spans(text):
    spans = []
    for match in find_in_code(INLINE_MOD_DECL, text):
        open_pos = match.end() - 1
        spans.append((open_pos, planner_cfg_helpers().brace_end(text, open_pos), match.group(1)))
    return spans


def enclosing_mod_parts(spans, pos):
    return [name for start, end, name in spans if start < pos < end]


def module_prefix_for(root, filepath):
    rel = filepath.relative_to(root).with_suffix("")
    parts = list(rel.parts)
    if parts and parts[-1] in {"mod", "lib", "main"}:
        parts = parts[:-1]
    return "::".join(parts)


def resolve_mod_prefixes(root, files, platform=None):
    planner = planner_cfg_helpers()
    root = root.resolve()
    parents = {filepath.resolve(): set() for filepath in files}
    for owner in parents:
        text = owner.read_text(encoding="utf-8")
        declarations = [match for match in planner.MODULE.finditer(text) if match[2] == ";"]
        if not declarations:
            continue
        folder = owner.parent if owner.stem in {"mod", "lib", "main"} else owner.with_suffix("")
        scopes = [
            (match.end() - 1, planner.brace_end(text, match.end() - 1), match[1], planner.attributes_before(text, match.start()))
            for match in planner.MODULE.finditer(text) if match[2] == "{"
        ]
        for match in declarations:
            name = match[1]
            attrs = planner.attributes_before(text, match.start())
            ancestors = [(name, attrs) for start, end, name, attrs in scopes if start < match.start() < end]
            enclosing = [name for name, _ in ancestors]
            scope = Path(planner.inline_module_scope(owner, folder, ancestors))
            for rel, platforms in planner.module_paths(attrs):
                if not platforms or (platform and platform not in platforms):
                    continue
                if rel:
                    candidate = ((scope if enclosing else owner.parent) / rel).resolve()
                    if candidate not in parents:
                        candidate = (scope / rel).resolve()
                else:
                    candidate = scope / f"{name}.rs"
                    if candidate not in parents:
                        candidate = scope / name / "mod.rs"
                if candidate in parents:
                    parents[candidate].add((owner, "::".join([*enclosing, name])))

    prefixes = {}

    def resolve(path, visiting):
        if path in visiting:
            return set()
        if path not in prefixes:
            mapped = {
                f"{parent}::{name}" if parent else name
                for owner, name in parents[path]
                for parent in resolve(owner, visiting | {path})
            }
            prefixes[path] = mapped or {module_prefix_for(root, path)}
        return prefixes[path]

    for path in parents:
        resolve(path, set())
    return prefixes


_PLANNER_CFG = None


def planner_cfg_helpers():
    global _PLANNER_CFG
    if _PLANNER_CFG is None:
        import importlib.util
        spec = importlib.util.spec_from_file_location("gpui_plan_cfg", Path(__file__).with_name("plan.py"))
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        _PLANNER_CFG = module
    return _PLANNER_CFG


def selects_platform(platforms, platform):
    return platform in platforms and (platform != "macos" or "linux" not in platforms)


def text_has_platform_cfg(text, platform):
    planner = planner_cfg_helpers()
    for match in re.finditer(r'#!?\[cfg\(([^\]]+)\)\]|\bcfg(?:_attr)?!?\(', text):
        raw = match.group(0)
        if match.group(1) is not None:
            cond = match.group(1)
        else:
            close = planner.balanced_parens(text, match.end() - 1)
            inner = text[match.end():close]
            cond = planner.first_arg(inner) if raw.startswith("cfg_attr") else inner
        platforms = planner.cfg_platforms(cond)
        if selects_platform(platforms, platform):
            return True
        if raw.startswith("cfg!") and platforms and ("linux" in platforms) != (platform in platforms):
            return True
    return False


def preceding_outer_attrs(text, pos):
    cursor = pos
    while cursor > 0:
        end = cursor
        while end > 0 and text[end - 1].isspace():
            end -= 1
        if end == 0 or text[end - 1] != "]":
            break
        depth = 0
        idx = end - 1
        while idx >= 0:
            ch = text[idx]
            if ch == "]":
                depth += 1
            elif ch == "[":
                depth -= 1
                if depth == 0:
                    break
            idx -= 1
        if depth != 0 or idx == 0 or text[idx - 1] != "#":
            break
        cursor = idx - 1
    return text[cursor:pos]


def windows_modules_may_have_tests(prefixes, mod_prefixes, inline):
    sources = list(inline)
    starts = tuple(prefixes)
    for path, bases in mod_prefixes.items():
        for base in bases:
            if (base + "::").startswith(starts):
                sources.append((base, path.read_text(encoding="utf-8")))
    resolved = {base + "::" for base, _ in sources}
    if not prefixes <= resolved:
        return True
    for base, text in sources:
        if re.search(r"!|#(?!\[(?:cfg\(|path\s*=))", text):
            return True
        for child in re.findall(r"\bmod\s+(\w+)\s*;", text):
            if f"{base}::{child}::" not in resolved:
                return True
    return False


def reads_all_sources(text):
    return 'env!("CARGO_MANIFEST_DIR")' in text and '.join("src")' in text


def helpers_that_read_all_sources(text):
    if not reads_all_sources(text):
        return []
    return [
        match.group(1) for match in find_in_code(re.compile(r'\bfn\s+(\w+)\s*\('), text)
        if (open_pos := text.find("{", match.end())) != -1 and reads_all_sources(brace_body(text, open_pos))
    ]


def uses_platform_test_inputs(text, platform, filesystem=False):
    if reads_all_sources(text):
        return True
    if filesystem and FILESYSTEM_CALL.search(text):
        return True
    if platform == "macos":
        return "primary_keys::" in text
    return platform == "windows" and re.search(r'include_str!\("[^"]*scripts/(windows/|release/windows-)', text) is not None


def scan_source_tree(root, platform, *, filesystem=False):
    planner = planner_cfg_helpers()
    cfg_attr = re.compile(r'#(!?)\[cfg(_attr)?\(([^\]]+)\)\]')
    mod_after = re.compile(r'\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*[;{]')
    prefixes = set()
    direct_tests = set()
    inline = []
    if not root.exists():
        return prefixes, direct_tests
    files = [root] if root.is_file() else sorted(root.rglob("*.rs"))
    mod_prefixes = {root.resolve(): {""}} if root.is_file() else resolve_mod_prefixes(root, files, platform)
    for filepath in files:
        text = filepath.read_text(encoding="utf-8")
        if "cfg" not in text and not uses_platform_test_inputs(text, platform, filesystem):
            continue
        bases = mod_prefixes[filepath.resolve()]
        spans = inline_mod_spans(text)

        def owners(pos, *suffix):
            parts = enclosing_mod_parts(spans, pos)
            for base in bases:
                yield "::".join(filter(None, (base, *parts, *suffix)))

        facade_platform_mod = False
        if "cfg_attr" in text and "path" in text:
            for match in PATH_MOD_DECL.finditer(text):
                attrs, name = match.groups()
                if "cfg_attr" not in attrs:
                    continue
                paths = planner.module_paths(attrs, test_only=platform == "windows")
                if any(targets != planner.ALL_OS and selects_platform(targets, platform) for _, targets in paths):
                    prefixes.update(f"{owner}::" for owner in owners(match.start(), name))
                    if any(bases) and "test" not in attrs:
                        facade_platform_mod = True
        for match in cfg_attr.finditer(text):
            inner, conditional, condition = match.groups()
            if conditional:
                if platform != "macos":
                    continue
                condition = planner.first_arg(condition)
            if not selects_platform(planner.cfg_platforms(condition), platform):
                continue
            if platform == "windows" and "test" in condition and ("windows", True) not in planner.cfg_builds(condition):
                continue
            if inner:
                prefixes.update(f"{base}::" if base else "" for base in bases)
                break
            followed = mod_after.match(text, match.end())
            if followed:
                if any(bases) and followed[0].endswith(";") and "test" not in condition:
                    facade_platform_mod = True
                for owner in owners(match.start(), followed.group(1)):
                    prefixes.add(f"{owner}::")
                    if platform == "windows" and followed[0].endswith("{"):
                        inline.append((owner, preceding_outer_attrs(text, match.start()) + followed[0][:-1] + brace_body(text, followed.end() - 1)))
        if platform == "windows" and facade_platform_mod:
            for match in re.finditer(r'#\[cfg\([^]]*\btest\b[^]]*\)\]', text):
                followed = mod_after.match(text, match.end())
                if not followed:
                    continue
                mod_pos = match.end() + re.search(r'(?:pub(?:\([^)]*\))?\s+)?mod\b', followed.group(0)).start()
                attrs = preceding_outer_attrs(text, match.start()) + text[match.start():mod_pos]
                if ("windows", True) not in planner.attr_builds(attrs):
                    continue
                for owner in owners(match.start(), followed.group(1)):
                    prefixes.add(f"{owner}::")
                    if followed[0].endswith("{"):
                        inline.append((owner, attrs + followed[0][mod_pos - match.end():-1] + brace_body(text, followed.end() - 1)))
        if "macro_rules!" in text and f'cfg!(target_os = "{platform}")' in text:
            prefixes.update(f"{base}::" if base else "" for base in bases)
        source_readers = helpers_that_read_all_sources(text)
        for match in TEST_FN.finditer(text):
            attrs, fn_name = match.group(1), match.group(2)
            if not TEST_ATTR.search(attrs):
                continue
            if text_has_platform_cfg(attrs, platform):
                direct_tests.update((owner, fn_name) for owner in owners(match.start()))
                continue
            open_pos = text.find("{", match.end())
            body = brace_body(text, open_pos) if open_pos != -1 else ""
            if text_has_platform_cfg(body, platform) or uses_platform_test_inputs(body, platform, filesystem) or any(
                re.search(rf'\b{name}\(', body) for name in source_readers
            ):
                direct_tests.update((owner, fn_name) for owner in owners(match.start()))
    if platform == "windows" and root.name == "src" and prefixes and "" not in prefixes and not direct_tests:
        if not windows_modules_may_have_tests(prefixes, mod_prefixes, inline):
            prefixes.clear()
    return prefixes, direct_tests


def discover_selectors(package, root=REPO, *, platform="macos"):
    crate_dir = package_dir(package, root)
    filesystem = platform == "macos" and package in planner_cfg_helpers().MACOS_FILESYSTEM_CRATES
    src_prefixes, src_tests = scan_source_tree(crate_dir / "src", platform, filesystem=filesystem)
    if platform == "macos" and package == "fs":
        src_prefixes.update({"atomic::", "beneath::", "file_coordination::", "opened_file::", "posix::"})
    if platform == "windows" and package == "fs":
        src_prefixes.update({"atomic::", "beneath::", "opened_file::"})
    if platform in ("macos", "windows") and package == "app":
        src_tests.update({
            ("host_window::conformance", "native_bridge_conforms_for_absent_windows_and_current_capabilities"),
            ("popup_host::conformance", "native_host_matches_the_current_desktop"),
        })
    if platform == "windows" and package == "app":
        src_prefixes.add("plugins::v3::command_line_stays_on_tests::")
        src_tests.update({
            ("hosted_desktop::tests", "nothing_starts_after_a_quit_that_ran_out_of_time_to_save"),
            ("hosted_desktop::tests", "what_starts_after_a_quit_starts_once_the_session_is_saved"),
            ("windows_updates::at_quit::tests", "an_installer_start_that_never_answers_ends_the_wait_and_forbids_a_second_try"),
            ("windows_updates::at_quit::tests", "an_installer_start_is_tried_a_second_way_only_after_a_real_refusal"),
        })
    manifest = crate_dir / "Cargo.toml"
    library = parse_manifest(manifest.read_text(encoding="utf-8")).get("lib", {}) if manifest.is_file() else {}
    targets = {library.get("name", package.replace("-", "_")): (src_prefixes, src_tests)}
    tests_dir = crate_dir / "tests"
    if tests_dir.exists():
        for entry in sorted(tests_dir.iterdir()):
            if entry.is_dir() and (entry / "main.rs").exists():
                targets[entry.name] = scan_source_tree(entry, platform, filesystem=filesystem)
            elif entry.is_file() and entry.suffix == ".rs":
                targets[entry.stem] = scan_source_tree(entry, platform, filesystem=filesystem)
    return targets


def focused_target(selected, target):
    return selected is None or any(selected.get(target, ()))


def is_selected(target_selectors, target, test_name):
    if target not in target_selectors:
        return False
    prefixes, direct_tests = target_selectors[target]
    if "" in prefixes:
        return True
    if any(test_name.startswith(prefix) for prefix in prefixes):
        return True
    leaf = test_name.rsplit("::", 1)[-1]
    for base_mod, fn_name in direct_tests:
        if leaf != fn_name:
            continue
        if not base_mod or test_name == fn_name or test_name.startswith(base_mod + "::"):
            return True
    return False


def standard_nextest_filter(packages, *, root=REPO):
    pkg_expr = " | ".join(f"package(={pkg})" for pkg in sorted(set(packages)))
    excluded = sorted({
        f"{pkg}::{target}"
        for pkg in packages
        for target in manifest_custom_harnesses(pkg, root=root)
    })
    if excluded:
        excl_expr = " | ".join(f"binary_id(={bid})" for bid in excluded)
        return f"({pkg_expr}) - ({excl_expr})"
    return pkg_expr


def partition_flags(partition):
    return ["--partition", partition] if partition else []


def list_nextest(
    flags, allowed_packages=None, custom_harnesses=(), filter_expr=None, partition=None, *, archive_file=None, selectors=None,
):
    if archive_file is not None:
        command = [
            "cargo-nextest", "nextest", "list",
            "--archive-file", str(archive_file),
            "--workspace-remap", ".",
            "--message-format", "json",
        ]
    else:
        command = ["cargo", "nextest", "list", *cargo_profile_flags(), *flags, "--message-format", "json"]
    if filter_expr:
        command += ["-E", filter_expr]
    command += partition_flags(partition)
    data = json.loads(capture(command))
    expected, ignored, identities = set(), set(), {}
    allowed_binaries = []
    custom_set = set(custom_harnesses)
    for binary_id, suite in data["rust-suites"].items():
        package, target = suite["package-name"], suite["binary-name"]
        if allowed_packages is not None and package not in allowed_packages:
            continue
        if selectors is not None and not focused_target(selectors[package], target):
            continue
        if (package, target) in custom_set:
            continue
        allowed_binaries.append(binary_id)
        for test, details in suite["testcases"].items():
            name = f"{package}/{target}/{test}"
            identities[binary_id, test] = name
            if details["ignored"]:
                ignored.add(name)
            elif details.get("filter-match", {}).get("reason") != "partition":
                expected.add(name)
    return data, expected, ignored, identities, sorted(allowed_binaries)


def nextest_serial_groups(serial_bundle_script):
    serial = {"serial-secret-service": "secret_service"}
    if serial_bundle_script:
        serial["serial-bundle-script"] = "bundle_script::"
    return serial


def nextest_config(junit, *, serial_bundle_script=False):
    serial = nextest_serial_groups(serial_bundle_script)
    parts = [
        f'[profile.ci]\nslow-timeout = {{ period = "{NEXTEST_SLOW_SECONDS}s", '
        f"terminate-after = {NEXTEST_SLOW_PERIODS} }}\n",
        f"[profile.ci.junit]\npath = {json.dumps(str(junit))}\n",
    ]
    parts += [f"[test-groups.{group}]\nmax-threads = 1\n" for group in serial]
    parts += [
        f'[[profile.ci.overrides]]\nfilter = "test({pattern})"\ntest-group = {json.dumps(group)}\n'
        for group, pattern in serial.items()
    ]
    return "\n".join(parts)


def run_nextest(flags, identities, scratch, expr=None, *, serial_bundle_script=False, partition=None, archive_file=None):
    junit = scratch / "junit.xml"
    config = scratch / "nextest.toml"
    config.write_text(nextest_config(junit, serial_bundle_script=serial_bundle_script))
    if archive_file is not None:
        command = [
            "cargo-nextest", "nextest", "run",
            "--archive-file", str(archive_file),
            "--workspace-remap", ".",
            "--config-file", str(config),
            "--profile", "ci",
            "--no-fail-fast",
            "--status-level", "slow",
            "--no-tests", "fail",
        ]
    else:
        command = [
            "cargo", "nextest", "run", *cargo_profile_flags(), *flags,
            "--config-file", str(config),
            "--profile", "ci",
            "--no-fail-fast",
            "--status-level", "slow",
            "--no-tests", "fail",
        ]
    if expr:
        command += ["-E", expr]
    command += partition_flags(partition)
    invoke(command)
    return {
        identities[case.attrib["classname"], case.attrib["name"]]
        for case in ET.parse(junit).iter("testcase")
        if case.find("failure") is None and case.find("error") is None and case.find("skipped") is None
    }


def report(expected=(), ignored=(), passed=(), doctests=0, ignored_doctests=0):
    return {
        "expected": sorted(expected),
        "ignored": sorted(ignored),
        "passed": sorted(passed),
        "doctests": doctests,
        "ignored_doctests": ignored_doctests,
    }


DOC_SOURCE = re.compile(
    r"//[/!][^\n]*(?:```|~~~)|//[/!](?: {4}| *\t)|/\*[*!]|"
    r"\bdoc\s*=|\binclude\s*!|\bpath\s*=\s*(?:r#*)?\"(?:/|[^\"]*\.\./)"
)


def package_has_doctests(package, root=REPO):
    crate_dir = package_dir(package, root)
    manifest = crate_dir / "Cargo.toml"
    if not manifest.is_file():
        return False
    lib = parse_manifest(manifest.read_text(encoding="utf-8")).get("lib", {})
    if lib.get("doctest") is False:
        return False
    source = crate_dir / lib.get("path", "src/lib.rs")
    if not source.is_file():
        return bool(lib)
    if not source.resolve().is_relative_to(crate_dir.resolve()):
        return True
    for path in crate_dir.rglob("*.rs"):
        if DOC_SOURCE.search(path.read_text(encoding="utf-8")):
            return True
    return False


def run_doctests(pkg_flags, packages, *, root=REPO, focused=False):
    selected = {pkg for pkg in packages if package_has_doctests(pkg, root)}
    if not selected:
        return 0, 0
    built = {pkg_flags[i + 1] for i, arg in enumerate(pkg_flags) if arg == "-p"}
    if not selected <= built:
        raise ValueError(f"doctest packages missing from the library build: {sorted(selected - built)}")
    command = [*cargo_test_command(pkg_flags, "--no-fail-fast", focused=focused), "--doc"]
    if selected == built:
        doc_log = capture(command, show=True)
    else:
        with tempfile.TemporaryDirectory(prefix="rustdoc-") as tmp:
            wrapper = Path(tmp) / ("rustdoc-filter.exe" if os.name == "nt" else "rustdoc-filter")
            invoke(["rustc", "--edition=2021", Path(__file__).with_name("rustdoc.rs"), "-o", wrapper])
            env = {
                **os.environ,
                "GPUI_RUSTDOC": os.environ.get("RUSTDOC") or "rustdoc",
                "RUSTDOC": str(wrapper),
                "GPUI_DOCTEST_PACKAGES": ",".join(sorted(selected)),
            }
            doc_log = capture(command, show=True, env=env)
    doc_results = [tuple(map(int, match)) for match in SUMMARY.findall(doc_log)]
    return sum(row[0] for row in doc_results), sum(row[2] for row in doc_results)


def wait_until_done(future):
    while not future.done():
        concurrent.futures.wait([future], timeout=SIGNAL_CHECK_SECONDS)


def wait_for_result(future):
    wait_until_done(future)
    return future.result(timeout=0)


def join_thread(thread):
    while thread.is_alive():
        thread.join(timeout=SIGNAL_CHECK_SECONDS)


def pool_results(pool, futures):
    try:
        return [wait_for_result(future) for future in futures]
    except BaseException:
        pool.cancel()
        raise


def run_lane(jobs):
    output = []
    try:
        for job in jobs:
            output.append(job())
    except (OSError, ValueError, subprocess.SubprocessError, KeyboardInterrupt):
        print("".join(output), end="", flush=True)
        raise
    return "".join(output)


def run_lanes(lanes, *, beside=None, reserved=0):
    lanes = [lane for lane in lanes if lane]
    if not lanes and beside is None:
        return None
    with WorkerPool(max_workers=len(lanes) + 1) as pool:
        futures = [pool.submit(run_lane, lane) for lane in lanes]
        beside_future = pool.submit(beside, *futures[:reserved]) if beside is not None else None
        errors = []
        result = None
        for future in futures:
            try:
                print(wait_for_result(future), end="", flush=True)
            except (OSError, ValueError, subprocess.SubprocessError) as error:
                errors.append(error)
        if beside_future is not None:
            try:
                result = wait_for_result(beside_future)
            except (OSError, ValueError, subprocess.SubprocessError) as error:
                errors.append(error)
    if errors:
        raise ValueError("\n".join(str(error) for error in causes(errors)))
    return result


def harness_job(executables, pair, *, note=None, gpu=None, **options):
    if pair == GOLDEN_IMAGES:
        options["env_extra"] = {**golden_images_env(), **(options.get("env_extra") or {})}

    def run():
        try:
            with gpu.turn(pair, options.get("cancelled")) if gpu else nullcontext():
                return run_harness_binary(*executables[pair], capture_output=True, **options)
        except TestFailed as error:
            if note is None:
                raise
            return note(error)

    return run


def run_portable(
    platform,
    packages,
    harnesses,
    *,
    partition=None,
    unify_packages=None,
    unify_harnesses=(),
    prune_stale=False,
):
    build_packages = sorted(set(packages) | set(unify_packages or ()))
    build_harnesses = tuple(dict.fromkeys([*harnesses, *unify_harnesses]))
    pkg_flags = package_flags(build_packages, build_harnesses)
    flags = ["--locked", *pkg_flags, "--lib", "--bins", "--tests"]
    active = set() if prune_stale else None
    executables, _ = build_all_tests(pkg_flags, harnesses, active_executables=active)
    if prune_stale:
        prune_stale_executables(active)
    base_filter = standard_nextest_filter(packages)
    _, expected, ignored, identities, _ = list_nextest(
        flags, allowed_packages=set(packages), custom_harnesses=harnesses, filter_expr=base_filter,
        partition=partition,
    )
    listed = set(identities.values()) - ignored
    with tempfile.TemporaryDirectory(prefix=f"gpui-{platform}-") as tmp:
        passed = (
            run_nextest(flags, identities, Path(tmp), expr=base_filter, partition=partition) if expected else set()
        )
    if passed != expected:
        raise ValueError(f"{platform}: missing {sorted(expected - passed)}, unexpected {sorted(passed - expected)}")
    return pkg_flags, executables, expected, ignored, passed, listed


def libtest_test_weight(name, package=""):
    for prefix, weight in LIBTEST_SINGLETON_WEIGHTS:
        if name.startswith(prefix):
            return weight
    if "secret_service" in name:
        return LIBTEST_SECRET_SERVICE_WEIGHT
    if package == "ui":
        return 2
    return 1


def is_singleton_libtest(name):
    return any(name.startswith(prefix) for prefix, _ in LIBTEST_SINGLETON_WEIGHTS)


class LibtestJob:
    def __init__(self, package, target, exe, manifest_dir, names, race=False, weight=None):
        self.package = package
        self.target = target
        self.exe = exe
        self.manifest_dir = manifest_dir
        self.names = names
        self.race = race
        self.waits = not race and len(names) == 1 and names[0].startswith(LIBTEST_WAITING_TESTS)
        self.weight = sum(libtest_test_weight(name, package) for name in names) if weight is None else weight
        self.reads_gpu = any(self.identity(name).startswith(MACOS_READS_GPU_PIXELS) for name in names)

    def identity(self, name):
        return f"{self.package}/{self.target}/{name}"


def shard_libtest_jobs(jobs, index, count, *, initial_loads=None):
    if count <= 1:
        return list(jobs)
    buckets = [[] for _ in range(count)]
    loads = list(initial_loads) if initial_loads is not None else [0] * count
    if len(loads) != count:
        raise ValueError(f"initial_loads length {len(loads)} != shard count {count}")
    race_loads = [0] * count
    ranked = sorted(
        enumerate(jobs),
        key=lambda item: (
            not item[1].race,
            -item[1].weight,
            -len(item[1].names),
            item[1].package,
            item[1].target,
            tuple(item[1].names),
            item[0],
        ),
    )
    for _, job in ranked:
        if job.race:
            target = min(
                range(count),
                key=lambda shard: (loads[shard] + race_loads[shard] * 2, race_loads[shard], len(buckets[shard]), shard),
            )
            race_loads[target] += job.weight
        else:
            target = min(range(count), key=lambda shard: (loads[shard], len(buckets[shard]), shard))
        buckets[target].append(job)
        loads[target] += job.weight
    return buckets[index - 1]


def shard_linux_libtest_jobs(jobs, index, count, harnesses):
    working = shard_libtest_jobs(
        [job for job in jobs if not job.waits], index, count, initial_loads=linux_shard_initial_loads(harnesses, count),
    )
    return working + shard_libtest_jobs([job for job in jobs if job.waits], index, count)


def libtest_env(manifest_dir):
    env = os.environ.copy()
    env["CARGO_MANIFEST_DIR"] = str(manifest_dir)
    return env


def list_libtests(exe, manifest_dir, *, ignored=False, cancelled=None):
    options = ["--list", *(["--ignored"] if ignored else [])]
    returncode, output = run_logged(
        [str(exe), *options], cwd=manifest_dir, env=libtest_env(manifest_dir), cancelled=cancelled,
        timeout=LIBTEST_CHUNK_TIMEOUT, label=f"{exe.name} {' '.join(options)}",
    )
    if returncode != 0:
        raise ValueError(f"listing {exe.name} failed (exit {returncode}):\n{output}")
    names = [line[:-len(": test")] for line in output.splitlines() if line.endswith(": test")]
    summary = LIBTEST_LIST_SUMMARY.findall(output)
    if len(summary) != 1 or int(summary[0]) != len(names):
        raise ValueError(
            f"could not read the test list of {exe.name}: read {len(names)} name(s), "
            f"libtest summary {summary or 'missing'}:\n{output}"
        )
    return names


def libtest_chunks(names, size, max_chars=LIBTEST_CHUNK_CHARS):
    if not names:
        return []
    count = max(1, -(-len(names) // size))
    while True:
        chunks = [names[start::count] for start in range(count)]
        if all(sum(len(name) + 3 for name in chunk) <= max_chars for chunk in chunks) or count >= len(names):
            return [chunk for chunk in chunks if chunk]
        count += 1


def linux_libtest_jobs(standard, packages):
    return unix_libtest_jobs(standard, packages, macos=False)


def macos_libtest_jobs(standard, packages, *, focused=False, selectors=None, cancelled=None, filter_inventory=False):
    if focused and selectors is None:
        selectors = focused_selectors(packages, "macos", MACOS_ONLY_TEST_CRATES)
    jobs, expected, ignored = unix_libtest_jobs(
        standard,
        packages,
        macos=True,
        selectors=selectors if focused else None,
        cancelled=cancelled,
        filter_inventory=filter_inventory,
    )
    for job in jobs:
        if job.identity(job.names[0]).startswith(MACOS_ENGINE_PROBES):
            job.weight = next(
                (weight for prefix, weight in MACOS_ENGINE_PROBE_WEIGHTS if job.names[0].startswith(prefix)),
                55,
            )
        elif job.package == "gpui_apple" and job.target == "gpui_apple" and len(job.names) == 1:
            job.weight = MACOS_APPLE_SINGLETON_WEIGHTS.get(job.names[0], job.weight)
        elif job.package == "app":
            if job.target == "app" and len(job.names) == 1:
                job.weight = MACOS_APP_SINGLETON_WEIGHTS.get(job.names[0], job.weight)
            for pattern, weight in MACOS_LIBTEST_WEIGHTS:
                if weight > job.weight and any(pattern in name for name in job.names):
                    job.weight = weight
    return jobs, expected, ignored


def list_binaries_parallel(binaries, *, cancelled=None):
    options = {"cancelled": cancelled} if cancelled is not None else {}

    def list_one(entry):
        exe, manifest_dir = entry
        skipped = set(list_libtests(exe, manifest_dir, ignored=True, **options))
        names = [name for name in list_libtests(exe, manifest_dir, **options) if name not in skipped]
        return skipped, names

    if len(binaries) <= 1:
        return [list_one(entry) for entry in binaries]
    with WorkerPool(max_workers=min(len(binaries), os.cpu_count() or 4)) as pool:
        return pool_results(pool, [pool.submit(list_one, entry) for entry in binaries])


def unix_libtest_jobs(standard, packages, *, macos, selectors=None, cancelled=None, filter_inventory=False):
    serial_patterns = nextest_serial_groups(serial_bundle_script=macos).values()
    chunk_size = LIBTEST_MACOS_CHUNK_TESTS if macos else LIBTEST_CHUNK_TESTS
    allowed = set(packages)
    integrations = {pkg for pkg, _, kinds, *_ in standard if "test" in kinds and pkg in allowed}
    custom = {(pkg, target) for pkg in integrations for target in manifest_custom_harnesses(pkg)}
    jobs, expected, ignored = [], set(), set()
    binaries_by_name = sorted(standard, key=lambda entry: (entry[0], entry[1], entry[2], entry[3].name))
    selected = []
    for pkg, target, kinds, exe, manifest_dir in binaries_by_name:
        if pkg not in allowed or ("test" in kinds and (pkg, target) in custom):
            continue
        selection = selectors[pkg] if selectors is not None else None
        if not focused_target(selection, target):
            continue
        selected.append((pkg, target, kinds, exe, manifest_dir, selection))
    runnable = len(selected)
    listings = list_binaries_parallel([(exe, manifest_dir) for _, _, _, exe, manifest_dir, _ in selected], cancelled=cancelled)
    for (pkg, target, kinds, exe, manifest_dir, selection), (skipped, names) in zip(selected, listings):
        if selection is not None and filter_inventory:
            names = [name for name in names if is_selected(selection, target, name)]
            skipped = {name for name in skipped if is_selected(selection, target, name)}
        ignored |= {f"{pkg}/{target}/{name}" for name in skipped}
        expected |= {f"{pkg}/{target}/{name}" for name in names}
        if selection is not None and not filter_inventory:
            names = [name for name in names if is_selected(selection, target, name)]
        serial = [name for name in names if any(pattern in name for pattern in serial_patterns)]
        serial_set = set(serial)
        singletons = [
            name for name in names if name not in serial_set and (
                is_singleton_libtest(name) or (macos and f"{pkg}/{target}/{name}".startswith(MACOS_ISOLATED_TESTS))
                or (macos and (pkg, target) == ("app", "app") and name in MACOS_APP_SINGLETON_WEIGHTS)
            )
        ]
        isolated = serial_set | set(singletons)
        rest = [name for name in names if name not in isolated]
        jobs += [
            LibtestJob(pkg, target, exe, manifest_dir, chunk, race=True)
            for chunk in libtest_chunks(serial, LIBTEST_RACE_CHUNK_TESTS)
        ]
        jobs += [LibtestJob(pkg, target, exe, manifest_dir, [name]) for name in singletons]
        size = MACOS_INTEGRATION_CHUNK_TESTS if macos and (pkg, target) == ("app", "integration") else chunk_size
        each = None if macos else LINUX_TEST_WEIGHTS.get(pkg)
        jobs += [
            LibtestJob(pkg, target, exe, manifest_dir, chunk, weight=each and each * len(chunk))
            for chunk in libtest_chunks(rest, size)
        ]
    if not expected and not macos:
        raise ValueError(
            f"linux: zero tests listed across {runnable} test binaries of {', '.join(sorted(allowed))}"
        )
    return jobs, expected, ignored


def windows_libtest_jobs(
    standard, packages, *, focused=False, portable_packages=(), discovered=None, cancelled=None, partial=False,
):
    if discovered is None:
        discovered = windows_selectors(packages, portable_packages) if focused else {}
    selectors = {pkg: targets for pkg, targets in discovered.items() if targets is not None}
    allowed = set(packages)
    custom = {(pkg, target) for pkg in packages for target in manifest_custom_harnesses(pkg)}
    jobs, expected, ignored = [], set(), set()
    binaries_by_name = sorted(standard, key=lambda entry: (entry[0], entry[1], entry[2], entry[3].name))
    selected = [
        (pkg, target, kinds, exe, manifest_dir)
        for pkg, target, kinds, exe, manifest_dir in binaries_by_name
        if pkg in allowed and not ("test" in kinds and (pkg, target) in custom)
    ]
    runnable = len(selected)
    listings = list_binaries_parallel([(exe, manifest_dir) for _, _, _, exe, manifest_dir in selected], cancelled=cancelled)
    for (pkg, target, kinds, exe, manifest_dir), (skipped, names) in zip(selected, listings):
        if pkg in selectors:
            names = [name for name in names if is_selected(selectors[pkg], target, name)]
            skipped = {name for name in skipped if is_selected(selectors[pkg], target, name)}
        ignored |= {f"{pkg}/{target}/{name}" for name in skipped}
        expected |= {f"{pkg}/{target}/{name}" for name in names}
        race = [name for name in names if pkg == "app" and "lib" in kinds and name.startswith(WINDOWS_RACE_LAB_PREFIX)]
        racing = set(race)
        singletons = [
            name for name in names
            if name not in racing and (is_singleton_libtest(name) or name in WINDOWS_SINGLETON_WEIGHTS)
        ]
        isolated = racing | set(singletons)
        rest = [name for name in names if name not in isolated]
        jobs += [
            LibtestJob(pkg, target, exe, manifest_dir, chunk, race=True, weight=WINDOWS_RACE_WEIGHTS.get(chunk[0]))
            for chunk in libtest_chunks(race, LIBTEST_RACE_CHUNK_TESTS)
        ]
        jobs += [
            LibtestJob(pkg, target, exe, manifest_dir, [name], weight=WINDOWS_SINGLETON_WEIGHTS.get(name))
            for name in singletons
        ]
        jobs += [LibtestJob(pkg, target, exe, manifest_dir, chunk) for chunk in libtest_chunks(rest, LIBTEST_CHUNK_TESTS)]
    if not expected and not partial and (not focused or "gpui_windows" in allowed):
        raise ValueError(
            f"windows: zero tests listed across {runnable} test binaries of {', '.join(sorted(allowed))}"
        )
    return jobs, expected, ignored


def run_libtest_job(job, *, cancelled=None):
    command = [str(job.exe), "--exact", "--test-threads=1", *job.names]
    returncode, output = run_logged(
        command, cwd=job.manifest_dir, env=libtest_env(job.manifest_dir), cancelled=cancelled,
        timeout=LIBTEST_CHUNK_TIMEOUT, label=f"libtest chunk {job.package}/{job.target}: {' '.join(job.names)}",
    )
    if was_stopped(returncode, cancelled):
        raise TestStopped(f"{job.package}/{job.target} was stopped")
    names = set(job.names)
    summaries = [tuple(map(int, row)) for row in SUMMARY.findall(output)]
    started = set(LIBTEST_STARTED.findall(output))
    if (
        returncode == 0
        and len(summaries) == 1
        and summaries[0][:3] == (len(names), 0, 0)
        and started == names
    ):
        return {job.identity(name) for name in names}
    reported = {name for name, outcome in LIBTEST_OUTCOME.findall(output) if outcome == "ok"}
    missing = sorted(names - reported)
    summary = f"{summaries[0][0]} of {len(names)} passed" if len(summaries) == 1 else "no single libtest summary"
    raise TestFailed(
        f"{job.package}/{job.target}: exit {returncode}, {summary}, not seen passing {missing}:\n{output}"
    )


class SharedGpu:
    def __init__(self):
        self.changed = threading.Condition()
        self.readers = self.enders = 0

    def start_reading(self):
        with self.changed:
            if self.enders:
                return False
            self.readers += 1
            return True

    def stop_reading(self):
        with self.changed:
            self.readers -= 1
            self.changed.notify_all()

    def wait_until(self, ready, label, cancelled):
        if not ready():
            print(f"==> {label} waits for the GPU", flush=True)
        while not ready():
            if cancelled is not None and cancelled.is_set():
                raise TestStopped(f"{label} was stopped")
            self.changed.wait(timeout=SIGNAL_CHECK_SECONDS)

    @contextmanager
    def turn(self, pair, cancelled=None):
        label = "harness " + "/".join(pair)
        if pair in MACOS_ENDS_WEBKIT_HARNESSES:
            with self.changed:
                self.enders += 1
                self.changed.notify_all()
            try:
                with self.changed:
                    self.wait_until(lambda: not self.readers, label, cancelled)
                yield
            finally:
                with self.changed:
                    self.enders -= 1
                    self.changed.notify_all()
        elif pair in MACOS_READS_GPU_PIXELS_HARNESSES:
            with self.changed:
                self.wait_until(lambda: not self.enders, label, cancelled)
                self.readers += 1
            try:
                yield
            finally:
                self.stop_reading()
        else:
            yield


class LibtestQueue:
    def __init__(self, race_limit, race_first=True, cancelled=None, waiting_lanes=0, note=None, gpu=None):
        self.gpu = gpu or SharedGpu()
        self.ready = threading.Condition()
        self.pending = []
        self.race_limit = race_limit
        self.race_first = race_first
        self.cancelled = cancelled
        self.waiting_lanes = waiting_lanes
        self.note = note
        self.running_races = self.total = self.done = 0
        self.passed = set()
        self.failures = []

    def add(self, jobs):
        with self.ready:
            self.total += len(jobs)
            self.pending.extend(jobs)
            self.pending.sort(key=lambda job: (self.race_first and not job.race, -job.weight, -len(job.names)))
            self.ready.notify_all()

    def take(self, waiting=False):
        with self.ready:
            while self.pending and not (self.cancelled and self.cancelled.is_set()):
                candidates = list(enumerate(self.pending))
                if waiting:
                    candidates = [entry for entry in candidates if entry[1].waits]
                    if not candidates:
                        return None
                elif self.waiting_lanes:
                    candidates.sort(key=lambda entry: entry[1].waits)
                for index, job in candidates:
                    if (not job.race or self.running_races < self.race_limit) and (
                        not job.reads_gpu or self.gpu.start_reading()
                    ):
                        self.running_races += job.race
                        return self.pending.pop(index)
                self.ready.wait(timeout=SIGNAL_CHECK_SECONDS)
            return None

    def work(self, lane=None, run_job=None, waiting=False):
        if lane is not None:
            try:
                lane.exception()
            except CancelledError:
                return
        while job := self.take(waiting):
            started = time.monotonic()
            outcome = "ok"
            try:
                names = run_job(job) if run_job else run_libtest_job(job, cancelled=self.cancelled)
            except (OSError, ValueError, subprocess.SubprocessError) as error:
                outcome = "stopped" if isinstance(error, TestStopped) else "FAILED"
                if self.note is not None and isinstance(error, TestFailed):
                    self.note(error)
                    continue
                if self.cancelled is not None:
                    raise
                with self.ready:
                    self.failures.append(str(error))
                    if self.pending and isinstance(error, subprocess.TimeoutExpired):
                        dropped = len(self.pending)
                        self.pending.clear()
                    else:
                        dropped = 0
                if dropped:
                    print(f"Timeout cancelled {dropped} queued chunks. Waiting for active workers.", flush=True)
            else:
                with self.ready:
                    self.passed.update(names)
            finally:
                if job.reads_gpu:
                    self.gpu.stop_reading()
                with self.ready:
                    self.running_races -= job.race
                    self.done += 1
                    done, total = self.done, self.total
                    self.ready.notify_all()
                elapsed = time.monotonic() - started
                slow = f": {' '.join(job.names)}" if elapsed >= LIBTEST_SLOW_SECONDS else ""
                print(
                    f"[{done}/{total}] {outcome} {job.package}/{job.target} "
                    f"{len(job.names)} test(s) in {elapsed:.1f}s{slow}",
                    flush=True,
                )


def run_libtest_jobs(jobs, *, workers, race_limit, race_first=True, run_job=None, reserved_lanes=(), cancelled=None, waiting_lanes=0, note=None, gpu=None):
    if isinstance(jobs, LibtestQueue):
        queue = jobs
    else:
        queue = LibtestQueue(race_limit, race_first, cancelled, waiting_lanes, note, gpu)
        queue.add(jobs)
    stopped = []

    def work(lane=None, waiting=False):
        try:
            queue.work(lane, run_job, waiting)
        except BaseException as error:
            with queue.ready:
                (stopped if isinstance(error, TestStopped) else queue.failures).append(str(error))
                queue.pending.clear()
                queue.ready.notify_all()
            if cancelled is not None:
                cancelled.set()
            stop_active_processes()

    lanes = [(lane, False) for lane in [None] * workers + list(reserved_lanes)] + [(None, True)] * queue.waiting_lanes
    with WorkerPool(max_workers=len(lanes)) as pool:
        try:
            for lane, waiting in lanes:
                pool.submit(work, lane, waiting)
            pool.wait_for_jobs()
        except KeyboardInterrupt:
            with queue.ready:
                queue.pending.clear()
                queue.ready.notify_all()
            raise
    if queue.failures:
        raise ValueError("\n".join(queue.failures))
    if stopped:
        raise TestStopped("\n".join(stopped))
    return queue.passed


def finish_portable(platform, output, harnesses, expected, ignored, passed, doctests, ignored_doctests, extra=None):
    result = report(expected, ignored, passed, doctests, ignored_doctests)
    result["harnesses"] = [f"{pkg}/{target}" for pkg, target in harnesses]
    result.update(extra or {})
    print(
        f"==> {platform}: {len(result['passed'])} passed, {len(result['ignored'])} ignored, "
        f"{doctests} doctests, {len(harnesses)} harnesses",
        flush=True,
    )
    output.write_text(json.dumps(result, indent=2) + "\n")


def target_root(root=REPO):
    configured = os.environ.get("CARGO_TARGET_DIR")
    return Path(configured).resolve() if configured else (root / "target").resolve()


def linux_tests_manifest(packages, harnesses, executables, standard, doctests, root=REPO, *, target_base=None):
    base = target_base or target_root(root)
    return {
        "root": str(root),
        "packages": sorted(packages),
        "harnesses": [f"{pkg}/{target}" for pkg, target in harnesses],
        "executables": [
            [pkg, target, repo_relative(exe, base), repo_relative(folder, root)]
            for (pkg, target), (exe, folder) in sorted(executables.items())
        ],
        "standard": [
            [pkg, target, list(kinds), repo_relative(exe, base), repo_relative(folder, root)]
            for pkg, target, kinds, exe, folder in standard
        ],
        "doctests": doctests[0],
        "ignored_doctests": doctests[1],
    }


def package_integration_tests(package, root=REPO):
    crate_dir = package_dir(package, root)
    manifest_path = crate_dir / "Cargo.toml"
    manifest = parse_manifest(manifest_path.read_text(encoding="utf-8")) if manifest_path.exists() else {}
    entries = manifest.get("test", [])
    custom = {entry["name"] for entry in entries if entry.get("harness") is False and "name" in entry}
    disabled = {entry["name"] for entry in entries if entry.get("test") is False and "name" in entry}
    tests = {
        entry["name"]
        for entry in entries
        if "name" in entry and entry["name"] not in custom and entry["name"] not in disabled
    }
    if manifest.get("package", {}).get("autotests", True) is not False:
        tests_dir = crate_dir / "tests"
        if tests_dir.is_dir():
            for entry in tests_dir.iterdir():
                if entry.is_dir() and (entry / "main.rs").exists():
                    name = entry.name
                elif entry.is_file() and entry.suffix == ".rs":
                    name = entry.stem
                else:
                    continue
                if name not in custom and name not in disabled:
                    tests.add(name)
    return tests


def linux_target_flags(packages, harnesses, root=REPO):
    tests = {target for _, target in harnesses}
    for pkg in packages:
        tests.update(package_integration_tests(pkg, root=root))
    return ["--lib", "--bins", *(arg for name in sorted(tests) for arg in ("--test", name))]


def linux_build_harnesses(packages, harnesses, unify_packages):
    if not unify_packages:
        return harnesses
    scope = set(packages) | set(unify_packages)
    return [pair for pair in LINUX_HARNESSES if pair[0] in scope]


def pack_with_doctests(pack, files, archive, base, flags, packages, root, *, focused=False, cancel=lambda: None):
    if not packages:
        print(pack(files, archive, base), end="", flush=True)
        return 0, 0
    kwargs = {"focused": True} if focused else {}
    with WorkerPool(max_workers=1) as pool:
        try:
            packed = pool.submit(pack, files, archive, base)
            counts = run_doctests(flags, packages, root=root, **kwargs)
            print(wait_for_result(packed), end="", flush=True)
        except BaseException:
            cancel()
            pool.stop()
            raise
        return counts


def build_linux_tests(
    packages,
    out_dir,
    *,
    run_harnesses=False,
    run_visual=False,
    root=REPO,
    unify_packages=None,
    prune_stale=False,
):
    harnesses = linux_harnesses(packages, run_harnesses=run_harnesses, run_visual=run_visual)
    allowed = set(packages)
    build_harnesses = linux_build_harnesses(packages, harnesses, unify_packages)
    pkg_flags = package_flags(allowed | set(unify_packages or ()), build_harnesses)
    runtime = set()
    active = set() if prune_stale else None
    out_dir.mkdir(parents=True, exist_ok=True)
    target_base = target_root(root)
    with linux_staging(out_dir, target_base, allowed) as (linked, pack, cancel):
        executables, standard = build_all_tests(
            pkg_flags,
            harnesses,
            runtime=runtime,
            runtime_packages=allowed if unify_packages else None,
            active_artifacts=active,
            target_flags=linux_target_flags(packages, harnesses, root=root),
            on_executable=linked,
        )
        custom = {(pkg, target) for pkg in allowed for target in manifest_custom_harnesses(pkg, root=root)}
        standard = [
            entry for entry in standard
            if entry[0] in allowed and not ("test" in entry[2] and (entry[0], entry[1]) in custom)
        ]
        needed_executables = {pair: executables[pair] for pair in harnesses}
        if ("gpui_linux", "shadow_knockout") in executables and "gpui_linux" in allowed:
            needed_executables[("gpui_linux", "shadow_knockout")] = executables[("gpui_linux", "shadow_knockout")]
        launched = {path for path in runtime if path.suffix.lower() == ".so" or path.parent == target_base / "debug"}
        files = runtime_files(launched | {exe for exe, _ in needed_executables.values()} | {entry[3] for entry in standard})
        archive = out_dir / LINUX_TESTS_ARCHIVE
        doctests = pack_with_doctests(pack, files, archive, target_base, pkg_flags, packages, root, cancel=cancel)
    if prune_stale:
        prune_stale_artifacts(active)
        prune_stale_executables(active)
    manifest = linux_tests_manifest(
        packages,
        harnesses,
        needed_executables,
        standard,
        doctests,
        root,
        target_base=target_base,
    )
    (out_dir / LINUX_TESTS_MANIFEST).write_text(json.dumps(manifest, indent=2) + "\n")
    print(
        f"==> linux build: {len(standard)} test binaries, {len(harnesses)} harnesses, "
        f"{doctests[0]} doctests passed",
        flush=True,
    )


def load_linux_tests(directory, packages, harnesses, root=REPO):
    manifest = json.loads((directory / LINUX_TESTS_MANIFEST).read_text())
    wanted = (sorted(packages), [f"{pkg}/{target}" for pkg, target in harnesses])
    if (manifest["packages"], manifest["harnesses"]) != wanted:
        raise ValueError(
            f"the build packed {manifest['packages']} with harnesses {manifest['harnesses']}, "
            f"but this shard tests {wanted[0]} with {wanted[1]}"
        )
    unpack_dir = directory / "bin"
    unpack_dir.mkdir(parents=True, exist_ok=True)
    unpack_test_archive(directory / LINUX_TESTS_ARCHIVE, unpack_dir, window=LINUX_ZSTD_WINDOW)
    executables = {
        (pkg, target): (unpack_dir / exe, root / folder)
        for pkg, target, exe, folder in manifest["executables"]
    }
    standard = [
        (pkg, target, tuple(kinds), unpack_dir / exe, root / folder)
        for pkg, target, kinds, exe, folder in manifest["standard"]
    ]
    return executables, standard, (manifest["doctests"], manifest["ignored_doctests"])


def linux_shard_initial_loads(harnesses, count):
    if count <= 1:
        return [0]
    loads = [0] * count
    if harnesses:
        loads[-1] = max(LINUX_HARNESS_SECONDS[pair] for pair in harnesses) * LINUX_WEIGHT_PER_HARNESS_SECOND
    return loads


def run_linux(
    packages,
    output,
    *,
    run_harnesses=False,
    run_visual=False,
    shard=(1, 1),
    unify_packages=None,
    prune_stale=False,
    archive=None,
):
    index, count = shard
    first, last = index == 1, index == count
    harnesses = linux_harnesses(packages, run_harnesses=run_harnesses, run_visual=run_visual)
    partition = f"count:{index}/{count}" if count > 1 else None
    if archive is not None:
        executables, standard, counted = load_linux_tests(archive, packages, harnesses)
        every_job, every_test, ignored = linux_libtest_jobs(standard, packages)
        jobs = shard_linux_libtest_jobs(every_job, index, count, harnesses)
        expected = {job.identity(name) for job in jobs for name in job.names}
        listed = every_test
        workers = os.cpu_count() or 4
        print(
            f"==> linux shard {index}/{count}: {len(expected)} of {len(listed)} tests "
            f"in {len(jobs)} of {len(every_job)} libtest chunks on {workers} workers",
            flush=True,
        )
        passed = run_libtest_jobs(
            jobs, workers=workers, race_limit=1, race_first=False, waiting_lanes=LIBTEST_WAITING_LANES,
        ) if jobs else set()
        if passed != expected:
            raise ValueError(f"linux: missing {sorted(expected - passed)}, unexpected {sorted(passed - expected)}")
        run_here = harnesses if last else []
        lanes = [
            [harness_job(executables, pair, xvfb_display=99 + idx)]
            for idx, pair in enumerate(run_here)
        ]
        run_lanes(lanes)
        doctests, ignored_doctests = counted if first else (0, 0)
    else:
        unify_harnesses = linux_build_harnesses(packages, harnesses, unify_packages)
        pkg_flags, executables, expected, ignored, passed, listed = run_portable(
            "linux",
            packages,
            harnesses,
            partition=partition,
            unify_packages=unify_packages,
            unify_harnesses=unify_harnesses,
            prune_stale=prune_stale,
        )
        print(f"==> linux shard {index}/{count}: {len(expected)} of {len(listed)} tests", flush=True)
        run_here = harnesses if last else []
        lanes = [
            [harness_job(executables, pair, xvfb_display=99 + idx)]
            for idx, pair in enumerate(run_here)
        ]
        doctests, ignored_doctests = 0, 0
        if first:
            doctests, ignored_doctests = run_lanes(lanes, beside=lambda: run_doctests(pkg_flags, packages))
        else:
            run_lanes(lanes)
    extra = {"shard": [index, count], "listed": sorted(listed)}
    if "gpui_linux" in packages and ("gpui_linux", "shadow_knockout") in executables:
        extra["shadow_knockout_exe"] = str(executables[("gpui_linux", "shadow_knockout")][0])
    finish_portable(
        f"linux {index}/{count}", output, run_here, expected, ignored if first else set(),
        passed, doctests, ignored_doctests,
        extra=extra,
    )


def parse_shard(text):
    index, slash, count = text.partition("/")
    if not (slash and index.isdigit() and count.isdigit() and 1 <= int(index) <= int(count)):
        raise argparse.ArgumentTypeError(f"'{text}' is not a shard such as 1/2")
    return int(index), int(count)


def windows_harnesses(run_harnesses, packages=None):
    if not run_harnesses:
        return []
    if run_harnesses == "focused":
        return [
            pair for pair in WINDOWS_HARNESSES
            if pair[0] == "gpui_platform" or (packages and pair[0] in packages)
        ]
    return list(WINDOWS_PLATFORM_HARNESSES if run_harnesses == "platform" else WINDOWS_HARNESSES)


def repo_relative(path, root=REPO):
    try:
        return Path(path).resolve().relative_to(root).as_posix()
    except ValueError:
        raise ValueError(f"{path} is outside {root}, so a test shard can't unpack it") from None


def runtime_files(paths):
    files = set()
    for path in paths:
        if path.is_dir():
            files.update(child for child in path.rglob("*") if child.is_file())
        elif path.is_file():
            files.add(path)
        else:
            raise ValueError(f"the test build reported {path}, which doesn't exist")
    return sorted(files)


def zstd_program():
    program = shutil.which("zstd")
    if not program:
        raise ValueError("zstd is not on PATH, so the test archive can't be packed or unpacked")
    return program


def pipe(producer, consumer, *, cwd):
    label = f"{Path(producer[0]).name} | {Path(consumer[0]).name}"
    limit = bounded(COMMAND_TIMEOUT, label)
    with tracked_child(producer, label, cwd=cwd, stdout=subprocess.PIPE) as upstream, upstream.stdout:
        try:
            with tracked_child(consumer, label, cwd=cwd, stdin=upstream.stdout) as downstream:
                upstream.stdout.close()
                downstream.wait(timeout=limit)
                upstream.wait(timeout=TEST_DEADLINE.remaining(60))
        except subprocess.TimeoutExpired:
            print(f"TIMEOUT: {label} ({upstream.pid})", flush=True)
            print(describe_process_tree(upstream.pid), flush=True)
            raise
    if upstream.returncode or downstream.returncode:
        raise ValueError(
            f"{producer[0]} exited {upstream.returncode} and {Path(consumer[0]).name} exited {downstream.returncode}"
        )


def is_elf_file(path):
    try:
        with path.open("rb") as handle:
            return handle.read(4) == ELF_MAGIC
    except OSError:
        return False


def strip_program():
    if not sys.platform.startswith("linux"):
        return None
    return shutil.which("strip")


def stage_linux_file(src, dest, strip_bin):
    dest.parent.mkdir(parents=True, exist_ok=True)
    if is_elf_file(src):
        result = subprocess.run(
            [strip_bin, "--strip-unneeded", "-o", str(dest), str(src)],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=bounded(COMMAND_TIMEOUT, "strip"),
        )
        if result.returncode == 0 and dest.is_file():
            shutil.copymode(src, dest)
            return
        dest.unlink(missing_ok=True)
    try:
        os.link(src, dest)
    except OSError:
        shutil.copy2(src, dest)


@contextmanager
def linux_staging(out_dir, target_base, allowed):
    strip_bin = strip_program()
    if not strip_bin:
        yield None, pack_linux_tests, lambda: None
        return
    with tempfile.TemporaryDirectory(prefix="gpui-stage-", dir=out_dir) as tmp, WorkerPool(max_workers=min(8, os.cpu_count() or 4)) as pool:
        stage = Path(tmp)
        pending = {}

        def schedule(path):
            if path not in pending:
                dest = stage / repo_relative(path, target_base)
                pending[path] = pool.submit(stage_linux_file, path, dest, strip_bin)

        def linked(pair, executable, kinds):
            if pair[0] in allowed:
                schedule(executable[0])

        def pack(files, archive, root):
            for path in files:
                schedule(path)
            pool_results(pool, [pending[path] for path in files])
            return pack_linux_tests(files, archive, root, stage=stage)

        yield linked, pack, pool.cancel


def pack_test_archive(files, archive, root, zstd_flags, *, stage=None):
    archive.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="gpui-pack-", dir=archive.parent) as tmp:
        tmp_path = Path(tmp)
        listing = tmp_path / "files.txt"
        listing.write_text("".join(f"{repo_relative(path, root)}\n" for path in files), encoding="utf-8")
        pipe(
            ["tar", "-cf", "-", "-T", str(listing)],
            [zstd_program(), "-T0", *zstd_flags, "-q", "-f", "-o", str(archive)],
            cwd=stage or root,
        )
    return f"==> packed {len(files)} files into {archive.name}, {archive.stat().st_size / 2**20:.0f} MiB\n"


def pack_windows_tests(files, archive, root=REPO):
    return pack_test_archive(files, archive, root, ["-1", "--long=27"])


def keep_windows_tests(files, archive, root=REPO):
    if archive is not None:
        archive.unlink(missing_ok=True)
    return f"==> kept {len(files)} files in {target_root(root)} for the tests of this job\n"


def pack_linux_tests(files, archive, root=REPO, *, stage=None):
    return pack_test_archive(files, archive, root, ["-1", LINUX_ZSTD_WINDOW], stage=stage)


def unpack_test_archive(archive, root=REPO, *, window="--long=27"):
    pipe([zstd_program(), "-d", window, "-q", "-c", str(archive)], ["tar", "-xf", "-"], cwd=root)


def windows_tests_manifest(packages, harnesses, executables, standard, doctests, root=REPO, *, doctests_ran=True):
    return {
        "root": str(root),
        "packages": sorted(packages),
        "harnesses": [f"{pkg}/{target}" for pkg, target in harnesses],
        "executables": [
            [pkg, target, repo_relative(exe, root), repo_relative(folder, root)]
            for (pkg, target), (exe, folder) in sorted(executables.items())
        ],
        "standard": [
            [pkg, target, list(kinds), repo_relative(exe, root), repo_relative(folder, root)]
            for pkg, target, kinds, exe, folder in standard
        ],
        "doctests": doctests[0],
        "ignored_doctests": doctests[1],
        "doctests_ran": doctests_ran,
    }


LIBRARY_KINDS = {"lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro"}


def test_feature_packages(unify_packages):
    return {"test-features"} if unify_packages else set()


def build_scoped_tests(packages, harnesses, unify_packages, *, require_translate_shim=False, **options):
    features = test_feature_packages(unify_packages)
    external = [pair for pair in harnesses if features and pair[0] not in packages]
    selected = [pair for pair in harnesses if pair not in external]
    flags = package_flags(set(packages) | features, selected)
    executables, standard = build_all_tests(flags, selected, require_translate_shim=require_translate_shim, **options)
    if external:
        targets = [arg for _, name in external for arg in ("--test", name)]
        built, _ = build_all_tests(package_flags(features, external), external, target_flags=targets, **options)
        executables.update((pair, built[pair]) for pair in external)
    return executables, standard, flags


def focused_named_batches(workspace, unified, named, *, library_scope, platform, root):
    targets = set().union(*named.values())
    blocked = {pair: set() for pair in targets}
    disabled_libs = set()
    for pkg in unified:
        own = named.get(pkg, ())
        for target in workspace[pkg]["targets"]:
            kinds = target["kind"]
            disabled = target.get("test") is False
            if disabled and LIBRARY_KINDS.intersection(kinds):
                disabled_libs.add(pkg)
            if "bin" in kinds and ("--bins",) in targets and ("--bins",) not in own:
                blocked[("--bins",)].add(pkg)
            for kind in kinds:
                pair = (f"--{kind}", target["name"])
                if pair not in targets or pair in own:
                    continue
                if disabled or (kind == "bin" and ("--bins",) in own):
                    blocked[pair].add(pkg)
                    continue
                path = repo_relative(target["src_path"], root)
                if planner_cfg_helpers().platform_path(path) not in (None, platform) or (
                    kind == "test" and target["name"] in manifest_custom_harnesses(pkg, root=root)
                ):
                    blocked[pair].add(pkg)

    batches = {frozenset(library_scope - disabled_libs): [("--lib",)]} if library_scope else {}
    for pair in sorted(targets):
        batch = frozenset(unified - blocked[pair])
        batches.setdefault(batch, []).append(pair)
    return batches


def focused_test_batches(workspace, packages, harnesses, selectors, *, platform, root=REPO, unify_packages=()):
    allowed = set(packages)
    features = test_feature_packages(unify_packages)
    cargo_harnesses = {pair: pair for pair in harnesses}
    if (
        platform == "windows" and features and "app" in allowed
        and "gpui_platform" not in allowed and WINDOWS_ATTACHED in cargo_harnesses
    ):
        cargo_harnesses[WINDOWS_ATTACHED] = WINDOWS_FOCUSED_ATTACHED
    libs = set()
    defaults = set()
    unified = set()
    named = {}
    for pkg, target in cargo_harnesses.values():
        named.setdefault(pkg, set()).add(("--test", target))
    for pkg, selected in selectors.items():
        targets = workspace[pkg]["targets"]
        enabled = [target for target in targets if target.get("test") is not False]
        gated = selected is None and pkg in allowed and any(
            "bin" in target["kind"] and target.get("required-features") for target in enabled
        )
        if gated and any("bin" in target["kind"] and target.get("test") is False for target in targets):
            defaults.add(pkg)
            named.pop(pkg, None)
            continue
        if selected is None and enabled:
            unified.add(pkg)
        custom = manifest_custom_harnesses(pkg, root=root) if pkg in allowed else set()
        for target in enabled:
            name, kinds = target["name"], target["kind"]
            if not focused_target(selected, name):
                continue
            if "test" in kinds:
                if pkg in allowed and name not in custom:
                    named.setdefault(pkg, set()).add(("--test", name))
            elif "bin" in kinds:
                if pkg in allowed:
                    flag = ("--bins",) if gated else ("--bin", name)
                    named.setdefault(pkg, set()).add(flag)
            elif LIBRARY_KINDS.intersection(kinds):
                libs.add(pkg)

    unified.update(libs, named)
    if defaults:
        yield frozenset(defaults), [], [pair for pair in harnesses if pair[0] in defaults]
    library_scope = unified & (allowed | features) if features else unified
    batches = focused_named_batches(
        workspace, unified, named, library_scope=library_scope if libs & allowed else set(), platform=platform, root=root,
    )
    for batch, targets in batches.items():
        expected = [pair for pair, (pkg, target) in cargo_harnesses.items() if pkg in batch and ("--test", target) in targets]
        yield batch | features, [arg for target in targets for arg in target], expected


def focused_selectors(packages, platform, native, *, root=REPO):
    return {
        pkg: None if pkg in native else discover_selectors(pkg, root=root, platform=platform)
        for pkg in sorted(set(packages))
    }


def windows_selectors(packages, portable_packages=(), *, root=REPO):
    path = os.environ.get("GPUI_WINDOWS_SELECTORS")
    if root == REPO and path and Path(path).is_file():
        revision, saved_portable, selectors = json.loads(Path(path).read_text())
        if (
            revision == os.environ.get("GITHUB_SHA")
            and set(saved_portable) == set(portable_packages)
            and set(selectors) == set(packages)
        ):
            print("Reusing Windows test discovery from cache restore", flush=True)
            return {
                pkg: None if targets is None else {
                    target: (set(prefixes), set(map(tuple, tests))) for target, (prefixes, tests) in targets.items()
                } for pkg, targets in selectors.items()
            }
    return focused_selectors(packages, "windows", WINDOWS_ONLY_TEST_CRATES | set(portable_packages), root=root)


def build_focused_windows_tests(
    packages, harnesses, *, unify_packages=(), portable_packages=(), root=REPO, selectors=None, **options,
):
    workspace = workspace_packages()
    manifest_names = workspace_manifest_names(workspace)
    if selectors is None:
        selectors = windows_selectors(packages, portable_packages, root=root)
    if options.get("on_executable") is not None:
        options["package_bins"] = workspace_bins(workspace)
    standard = []
    executables = {}
    allowed = set(packages)
    library_packages = set(portable_packages)
    runtime = options.get("runtime")
    for batch, targets, expected in focused_test_batches(
        workspace, packages, harnesses, selectors, platform="windows", root=root, unify_packages=unify_packages,
    ):
        flags = package_flags(batch, [pair for pair in WINDOWS_HARNESSES if pair[0] in batch])
        cargo_harnesses = {pair: pair for pair in expected}
        if WINDOWS_FOCUSED_ATTACHED[1] in targets:
            flags += ["--features", "test-features/focused-windows"]
            cargo_harnesses[WINDOWS_ATTACHED] = WINDOWS_FOCUSED_ATTACHED
        if not targets or "--lib" in targets:
            library_packages.update(batch)
        built, entries = build_all_tests(
            flags, list(cargo_harnesses.values()), target_flags=targets, manifest_names=manifest_names,
            focused=not portable_packages, **options,
        )
        for pair, cargo_pair in cargo_harnesses.items():
            exe, folder = built[cargo_pair]
            executables[pair] = (exe, folder if pair == cargo_pair else package_dir(pair[0], root))
        for entry in entries:
            pkg, target, kinds, exe, _ = entry
            if "test" in kinds and (pkg, target) in cargo_harnesses.values():
                continue
            if pkg in allowed and focused_target(selectors[pkg], target):
                standard.append(entry)
            elif runtime is not None:
                runtime.discard(exe)
    library_flags = package_flags(library_packages, [pair for pair in WINDOWS_HARNESSES if pair[0] in library_packages])
    return executables, standard, library_flags


def windows_test_scope(packages, run_harnesses, portable_packages, root=REPO):
    if run_harnesses == "mixed":
        if not portable_packages or not set(portable_packages) < (set(packages) - {"gpui_windows"}):
            raise ValueError("mixed Windows tests require a nonempty subset of portable crates")
    elif portable_packages:
        raise ValueError("only mixed Windows tests accept portable crates")
    if run_harnesses in ("focused", "mixed"):
        docs = set(portable_packages)
        if "gpui_windows" in packages and package_has_doctests("gpui_windows", root):
            docs.add("gpui_windows")
        return True, docs
    return False, set(packages)


def portable_windows_tests(standard, packages, root):
    selectors = focused_selectors(packages, "windows", WINDOWS_ONLY_TEST_CRATES, root=root)
    return {
        exe for pkg, target, _, exe, _ in standard
        if pkg in selectors and not focused_target(selectors[pkg], target)
    }


def build_windows_tests(
    packages,
    out_dir=None,
    *,
    run_harnesses=False,
    root=REPO,
    unify_packages=None,
    prune_stale=False,
    full_windows=False,
    portable_packages=(),
    in_place=False,
    streaming=None,
):
    if in_place and run_harnesses != "focused":
        raise ValueError("only focused Windows tests run in the target directory that built them")
    focused, doc_packages = windows_test_scope(packages, run_harnesses, portable_packages, root)
    harnesses = windows_harnesses(run_harnesses, packages)
    allowed = set(packages)
    unify = set(unify_packages or ())
    allowed_harnesses = set(harnesses)
    runtime_pkgs = allowed | {pkg for pkg, _ in harnesses}
    runtime = set()
    active = set() if prune_stale else None
    options = dict(
        runtime=runtime,
        runtime_packages=runtime_pkgs if unify else None,
        active_artifacts=active,
    )
    if streaming is not None:
        options.update(on_executable=streaming.linked, cancelled=streaming.cancelled, selectors=streaming.selectors)
    if focused:
        executables, standard, pkg_flags = build_focused_windows_tests(
            packages, harnesses, unify_packages=unify, portable_packages=portable_packages, root=root, **options,
        )
    else:
        executables, standard, pkg_flags = build_scoped_tests(packages, harnesses, unify, **options)
    custom = {(pkg, target) for pkg in runtime_pkgs for target in manifest_custom_harnesses(pkg, root=root)}
    dead_harnesses = {
        exe for pair, (exe, _) in executables.items()
        if pair in custom and pair not in allowed_harnesses
    }
    if unify:
        executables = {pair: val for pair, val in executables.items() if pair in allowed_harnesses or pair[0] in allowed}
        standard = [entry for entry in standard if entry[0] in allowed or (entry[0], entry[1]) in allowed_harnesses]
    executables = {pair: val for pair, val in executables.items() if pair not in custom or pair in allowed_harnesses}
    standard = [entry for entry in standard if not ("test" in entry[2] and (entry[0], entry[1]) in custom)]
    runtime -= dead_harnesses
    runtime.discard(target_root(root) / "debug" / "ardia.exe")
    files = runtime_files(runtime | {exe for exe, _ in executables.values()} | {entry[3] for entry in standard})
    archive = None
    if streaming is None:
        out_dir.mkdir(parents=True, exist_ok=True)
        archive = out_dir / WINDOWS_TESTS_ARCHIVE
    doctests = pack_with_doctests(
        keep_windows_tests if in_place else pack_windows_tests, files, archive, root, pkg_flags, doc_packages, root,
        focused=focused and not portable_packages,
    )
    if streaming is not None:
        streaming.finish(executables, standard)
    if prune_stale:
        active.update(path for path in files if path.suffix == ".exe")
        focused_packages = set(runtime_pkgs) if focused else set()
        if run_harnesses in ("all", "mixed"):
            portable = allowed if run_harnesses == "all" else set(portable_packages)
            retired = portable_windows_tests(standard, portable, root)
            active = {
                path for path in active if path not in retired and not (
                    path.suffix in {".pdb", ".exp", ".ilk"} and path.with_suffix(".exe") in retired
                )
            }
            focused_packages.update(portable)
        prune_stale_artifacts(
            active, [target_root(root) / "debug"], focused_packages=focused_packages,
            complete_graph=full_windows and run_harnesses == "focused", test_cache=True,
        )
        try:
            prune_compiler_outputs(target_root(root) / "debug", test_artifacts=active)
        except OSError as error:
            print(f"==> stopped Windows compiler output pruning: {error}", flush=True)
    if streaming is not None:
        return doctests
    manifest = windows_tests_manifest(packages, harnesses, executables, standard, doctests, root, doctests_ran=bool(doc_packages))
    manifest["portable_packages"] = sorted(portable_packages)
    manifest["in_place"] = in_place
    (out_dir / WINDOWS_TESTS_MANIFEST).write_text(json.dumps(manifest, indent=2) + "\n")
    print(
        f"==> windows build: {len(standard)} test binaries, {len(harnesses)} harnesses, "
        f"{doctests[0]} doctests passed",
        flush=True,
    )
    return doctests


def load_windows_tests(directory, packages, harnesses, root=REPO, *, require_doctests=True, portable_packages=()):
    manifest = json.loads((directory / WINDOWS_TESTS_MANIFEST).read_text())
    built_root = Path(manifest["root"])
    same_root = os.path.normcase(str(built_root)) == os.path.normcase(str(root))
    if not same_root:
        try:
            same_root = built_root.exists() and built_root.resolve() == root.resolve()
        except OSError:
            same_root = False
    if not same_root:
        raise ValueError(f"the tests were built in {manifest['root']}, not {root}, so their compiled-in paths are wrong here")
    wanted = (sorted(packages), [f"{pkg}/{target}" for pkg, target in harnesses])
    if (manifest["packages"], manifest["harnesses"]) != wanted:
        raise ValueError(
            f"the build packed {manifest['packages']} with harnesses {manifest['harnesses']}, "
            f"but this shard tests {wanted[0]} with {wanted[1]}"
        )
    if manifest.get("portable_packages", []) != sorted(portable_packages):
        raise ValueError("the Windows build and shard disagree on portable crates")
    if require_doctests and not manifest.get("doctests_ran", True):
        raise ValueError("the build skipped doctests (focused mode), so it cannot satisfy a shard that requires doctests")
    if not manifest.get("in_place"):
        unpack_test_archive(directory / WINDOWS_TESTS_ARCHIVE, root)
    executables = {(pkg, target): (root / exe, root / folder) for pkg, target, exe, folder in manifest["executables"]}
    standard = [(pkg, target, tuple(kinds), root / exe, root / folder) for pkg, target, kinds, exe, folder in manifest["standard"]]
    return executables, standard, (manifest["doctests"], manifest["ignored_doctests"])


def gpui_windows_lib(standard):
    found = [(exe, folder) for pkg, _, kinds, exe, folder in standard if pkg == "gpui_windows" and "lib" in kinds]
    if len(found) != 1:
        raise ValueError(f"the gpui_windows checks need its one lib test binary, found {len(found)}")
    return found[0]


def run_gpui_windows_checks(standard, *, cancelled=None):
    exe, folder = gpui_windows_lib(standard)
    ran = []
    for name, selector, options, count in GPUI_WINDOWS_CHECKS:
        command = [str(exe), selector, *options]
        returncode, output = run_logged(
            command, cwd=folder, env=libtest_env(folder), timeout=LIBTEST_CHUNK_TIMEOUT, label=f"gpui_windows {name}",
            cancelled=cancelled,
        )
        print(f"+ {exe.name} {selector} {' '.join(options)}\n{output}", end="", flush=True)
        summaries = [tuple(map(int, row)) for row in SUMMARY.findall(output)]
        if returncode or len(summaries) != 1:
            raise ValueError(f"gpui_windows {name}: exit {returncode}, wanted {count} passed, read {summaries}")
        passed = summaries[0][0]
        if not passed:
            raise ValueError(
                f"gpui_windows {name}: no test ran for {selector}. Check its selector and ignore options in GPUI_WINDOWS_CHECKS "
                f"in scripts/ci/test-runner.py: a test may have moved, been renamed, or gained or lost #[ignore]"
            )
        if passed != count:
            raise ValueError(
                f"gpui_windows {name}: {passed} tests passed, but GPUI_WINDOWS_CHECKS in scripts/ci/test-runner.py expects {count}. "
                f"If you added or removed a test under {selector}, set its count there to {passed}"
            )
        ran.append(name)
    return ran


def runs_beside_harnesses(job):
    return WINDOWS_BESIDE_HARNESSES_WEIGHTS.keys() >= set(job.names)


def run_windows_tests(jobs, workers, on_the_desktop):
    beside = [job for job in jobs if runs_beside_harnesses(job)]
    first = [job for job in jobs if job not in beside]
    lanes = min(len(beside), max(1, workers // 2))
    queue = LibtestQueue(WINDOWS_RACE_LAB_THREADS)
    queue.add(beside)
    errors = []
    passed, result = set(), None
    with WorkerPool(max_workers=1) as pool:
        running = None
        try:
            if beside:
                running = pool.submit(run_libtest_jobs, queue, workers=lanes, race_limit=WINDOWS_RACE_LAB_THREADS)
            try:
                if first:
                    passed |= run_libtest_jobs(first, workers=max(1, workers - lanes), race_limit=WINDOWS_RACE_LAB_THREADS)
                result = on_the_desktop()
            except (OSError, ValueError, subprocess.SubprocessError) as error:
                errors.append(error)
            if running is not None:
                try:
                    passed |= wait_for_result(running)
                except ValueError as error:
                    errors.append(error)
        except BaseException:
            with queue.ready:
                queue.pending.clear()
                queue.ready.notify_all()
            pool.stop()
            raise
    if len(errors) == 1:
        raise errors[0]
    if errors:
        raise ValueError("\n".join(str(error) for error in errors))
    return passed, result


def run_windows(packages, output, *, run_harnesses=False, archive=None, gpui_windows_checks=False, portable_packages=()):
    focused, doc_packages = windows_test_scope(packages, run_harnesses, portable_packages)
    harnesses = windows_harnesses(run_harnesses, packages)
    if archive is None:
        if focused:
            executables, standard, pkg_flags = build_focused_windows_tests(packages, harnesses, portable_packages=portable_packages)
        else:
            pkg_flags = package_flags(packages, harnesses)
            executables, standard = build_all_tests(pkg_flags, harnesses)
        doctests = (
            (lambda: run_doctests(pkg_flags, doc_packages, focused=True))
            if focused and not portable_packages
            else (lambda: run_doctests(pkg_flags, doc_packages))
        )
    else:
        executables, standard, counted = load_windows_tests(
            archive, packages, harnesses, require_doctests=bool(doc_packages), portable_packages=portable_packages,
        )
        doctests = lambda: counted
    jobs, expected, ignored = windows_libtest_jobs(
        standard, packages, focused=focused, portable_packages=portable_packages,
    )
    workers = os.cpu_count() or 4
    print(f"==> windows: {len(expected)} tests in {len(jobs)} libtest chunks on {workers} workers", flush=True)

    def on_the_desktop():
        lanes = [[harness_job(executables, pair) for pair in harnesses]]
        counts = run_lanes(lanes, beside=doctests if doc_packages else None) or (0, 0)
        return counts, run_gpui_windows_checks(standard) if gpui_windows_checks else []

    passed, ((doctest_count, ignored_doctests), checks) = run_windows_tests(jobs, workers, on_the_desktop)
    if passed != expected:
        raise ValueError(f"windows: missing {sorted(expected - passed)}, unexpected {sorted(passed - expected)}")
    finish_portable(
        "windows", output, harnesses, expected, ignored, passed, doctest_count, ignored_doctests,
        extra={"shard": [1, 1], "listed": sorted(expected), "checks": checks},
    )


class StreamedTests:
    def __init__(self):
        self.cancelled = threading.Event()
        self.errors = []
        self.failures = []
        self.gpu = SharedGpu()

    def note(self, error):
        self.failures.append(str(error))
        print(f"FAILED, the other tests go on: {error}", flush=True)
        return ""

    def run(self, task, *args):
        try:
            if self.cancelled.is_set():
                if self.errors:
                    raise self.errors[0]
                raise CancelledError()
            return task(*args)
        except BaseException as error:
            if not self.cancelled.is_set():
                self.errors.append(error)
                self.cancelled.set()
                stop_active_processes()
            raise


class WindowsTests(StreamedTests):
    def __init__(self, desktop, listing, workers, packages, harnesses, selectors, *, checks=False):
        super().__init__()
        self.desktop = desktop
        self.listing = listing
        self.workers = workers
        self.packages = packages
        self.harnesses = harnesses
        self.selectors = selectors
        self.checks = checks
        self.checked = None
        self.executables = {}
        self.lane = []
        self.early = []
        self.listed = {}
        self.expected = set()
        self.ignored = set()
        self.queue = LibtestQueue(WINDOWS_RACE_LAB_THREADS, cancelled=self.cancelled)

    def run_harness(self, pair):
        print(harness_job(self.executables, pair, cancelled=self.cancelled)(), end="", flush=True)

    def run_checks(self, entry):
        return run_gpui_windows_checks([entry], cancelled=self.cancelled)

    def on_the_desktop(self, task, *args):
        future = self.desktop.submit(self.run, task, *args)
        self.lane.append(future)
        return future

    def start(self, entry):
        listing = windows_libtest_jobs(
            [entry], [entry[0]], focused=True, discovered=self.selectors, cancelled=self.cancelled, partial=True,
        )
        sweeps = [job for job in listing[0] if runs_beside_harnesses(job)]
        self.queue.add(sweeps)
        for _ in sweeps[:WINDOWS_EARLY_WORKERS]:
            self.early.append(self.workers.submit(self.run, self.queue.work))
        return listing

    def linked(self, pair, executable, kinds=("test",)):
        if "test" in kinds and pair == WINDOWS_FOCUSED_ATTACHED:
            pair, executable = WINDOWS_ATTACHED, (executable[0], package_dir(WINDOWS_ATTACHED[0]))
        package, target = pair
        if "test" in kinds and pair in self.harnesses:
            if pair not in self.executables:
                self.executables[pair] = executable
                self.on_the_desktop(self.run_harness, pair)
            elif self.executables[pair] != executable:
                raise ValueError(f"conflicting harness binaries for {pair}")
            return
        if package not in self.packages or not focused_target(self.selectors[package], target):
            return
        entry = (package, target, kinds, *executable)
        if entry in self.listed or ("test" in kinds and target in manifest_custom_harnesses(package)):
            return
        self.listed[entry] = self.listing.submit(self.run, self.start, entry)
        if self.checks and self.checked is None and package == "gpui_windows" and "lib" in kinds:
            self.checked = self.on_the_desktop(self.run_checks, entry)

    def work(self, released):
        self.queue.work()
        wait_for_result(released)
        self.queue.work()

    def finish(self, executables, standard):
        for pair in self.harnesses:
            self.linked(pair, executables[pair])
        for package, target, kinds, exe, folder in standard:
            self.linked((package, target), (exe, folder), kinds)
        if self.listed.keys() != set(standard):
            raise ValueError(f"windows: the streamed and built test binaries differ: {self.listed.keys() ^ set(standard)}")
        if self.checks:
            gpui_windows_lib(standard)
        jobs = []
        for future in self.listed.values():
            found, expected, ignored = wait_for_result(future)
            jobs += found
            self.expected |= expected
            self.ignored |= ignored
        if not self.expected and "gpui_windows" in self.packages:
            raise ValueError(f"windows: zero tests listed across {len(standard)} test binaries of {', '.join(sorted(self.packages))}")
        released = self.on_the_desktop(self.queue.add, [job for job in jobs if not runs_beside_harnesses(job)])
        spare = max(1, (os.cpu_count() or 4) - WINDOWS_EARLY_WORKERS)
        print(
            f"==> windows: {len(self.expected)} tests in {len(jobs)} libtest chunks on {spare + WINDOWS_EARLY_WORKERS} workers",
            flush=True,
        )
        with WorkerPool(max_workers=spare) as burst:
            lanes = [self.workers.submit(self.run, self.work, released) for _ in range(WINDOWS_EARLY_WORKERS)]
            lanes += [burst.submit(self.run, self.work, released) for _ in range(spare)]
            for future in (*self.lane, *lanes, *self.early):
                wait_for_result(future)
        if self.errors:
            raise self.errors[0]
        passed = self.queue.passed
        if passed != self.expected:
            raise ValueError(f"windows: missing {sorted(self.expected - passed)}, unexpected {sorted(passed - self.expected)}")


def run_windows_in_place(packages, output, *, run_harnesses="focused", gpui_windows_checks=False, portable_packages=(), **build):
    harnesses = windows_harnesses(run_harnesses, packages)
    selectors = windows_selectors(packages, portable_packages)
    with WorkerPool(max_workers=1) as desktop, WorkerPool(max_workers=2) as listing, \
            WorkerPool(max_workers=WINDOWS_EARLY_WORKERS) as workers:
        streaming = WindowsTests(desktop, listing, workers, packages, harnesses, selectors, checks=gpui_windows_checks)
        try:
            doctests = build_windows_tests(
                packages, run_harnesses=run_harnesses, portable_packages=portable_packages, in_place=True,
                streaming=streaming, **build,
            )
        except BaseException:
            streaming.cancelled.set()
            for started in (desktop, listing, workers):
                started.stop()
            if streaming.errors:
                raise streaming.errors[0] from None
            raise
    finish_portable(
        "windows", output, harnesses, streaming.expected, streaming.ignored, streaming.queue.passed, *doctests,
        extra={
            "shard": [1, 1], "listed": sorted(streaming.expected),
            "checks": wait_for_result(streaming.checked) if streaming.checked else [],
        },
    )


def start_clippy(packages, target_dir=None):
    env = os.environ.copy()
    if target_dir is not None:
        env["CARGO_TARGET_DIR"] = str(target_dir)
    crates = [package for package in packages if not package.startswith("gpui")]
    command = [str(REPO / "scripts" / "build" / "check.sh"), "--crates", ",".join(crates) or "none", "clippy"]
    print("+", *command, flush=True)
    log = tempfile.TemporaryFile(mode="w+", **UTF8_OUTPUT)
    process = subprocess.Popen(command, cwd=REPO, env=env, text=True, stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
    return process, log


def wait_for_ffmpeg(cancelled=None):
    status_env = os.environ.get("GPUI_FFMPEG_STATUS", "").strip()
    if not status_env:
        return
    status_path = Path(status_env)
    log_env = os.environ.get("GPUI_FFMPEG_LOG", "").strip()
    deadline = time.monotonic() + 600
    cancelled = cancelled or threading.Event()
    while not status_path.is_file() and time.monotonic() < deadline:
        if cancelled.wait(0.5):
            return
    if log_env:
        log_path = Path(log_env)
        if log_path.is_file():
            print(log_path.read_text(**UTF8_OUTPUT), end="", flush=True)
    if not status_path.is_file():
        raise ValueError("ffmpeg install did not finish in 10 minutes")
    rc = status_path.read_text(**UTF8_OUTPUT).strip()
    if rc != "0":
        raise ValueError(f"ffmpeg install failed with exit code {rc}")
    for tool in ("/opt/homebrew/bin/ffmpeg", "/opt/homebrew/bin/ffprobe"):
        subprocess.run([tool, "-version"], stdout=subprocess.DEVNULL, check=True, timeout=60)


def finish_clippy(clippy, *, cancel=False):
    process, log = clippy
    try:
        if cancel:
            raise KeyboardInterrupt
        code = process.wait(timeout=bounded(COMMAND_TIMEOUT, "clippy"))
    except (subprocess.TimeoutExpired, KeyboardInterrupt):
        previous = signal.signal(signal.SIGINT, signal.SIG_IGN)
        try:
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except (ProcessLookupError, PermissionError):
                pass
            process.wait(timeout=10)
        finally:
            signal.signal(signal.SIGINT, previous)
        raise
    finally:
        log.seek(0)
        print(log.read(), end="", flush=True)
        log.close()
    if code:
        raise ValueError(f"clippy failed (exit {code})")


def macos_harness_commands(targets, executables):
    commands = {}
    for pair in targets:
        if pair == MACOS_APP_HARNESS:
            for name in MACOS_APP_CASES:
                commands[("app", name)] = (*executables[pair], name)
        else:
            commands[pair] = executables[pair]
    return commands


def split_macos_harnesses(harnesses):
    headless = [pair for pair in harnesses if pair in MACOS_HEADLESS_HARNESSES]
    own_lane = [pair for pair in harnesses if pair in MACOS_OWN_LANE_HARNESSES]
    attached = [pair for pair in harnesses if pair in MACOS_ATTACHED_HARNESSES]
    taken = set(headless) | set(own_lane) | set(attached)
    serial = [pair for pair in harnesses if pair not in taken]
    return headless, own_lane, serial, attached


def harness_lanes(executables, pairs, **options):
    lanes = []
    for pair in pairs:
        whole = pair == MACOS_RENDERER_FREE_SCALE and "ARDIA_SCALE_SESSION_DIR" in os.environ
        if pair in MACOS_HARNESS_PARTS and not whole:
            name, parts = MACOS_HARNESS_PARTS[pair]
            lanes += [[harness_job(executables, pair, env_extra={name: part}, **options)] for part in parts]
        else:
            lanes.append([harness_job(executables, pair, **options)])
    return lanes


def macos_selectors(packages):
    path = os.environ.get("GPUI_MACOS_SELECTORS")
    if path and Path(path).is_file():
        revision, selectors = json.loads(Path(path).read_text())
        if revision == os.environ.get("GITHUB_SHA") and set(selectors) == set(packages):
            print("Reusing macOS test discovery from cache restore", flush=True)
            return {
                pkg: None if targets is None else {
                    target: (set(prefixes), set(map(tuple, tests))) for target, (prefixes, tests) in targets.items()
                } for pkg, targets in selectors.items()
            }
    return focused_selectors(packages, "macos", MACOS_ONLY_TEST_CRATES)


def build_macos_tests(packages, harnesses, all_tests, unify_packages, active, streaming):
    options = {"active_artifacts": active}
    if streaming:
        options.update(on_executable=streaming.linked, cancelled=streaming.cancelled)
    if all_tests:
        executables, standard, _ = build_scoped_tests(
            packages, harnesses, unify_packages, require_translate_shim=("app" in packages), **options,
        )
        return executables, standard, {}

    workspace = workspace_packages()
    manifest_names = workspace_manifest_names(workspace)
    bins = workspace_bins(workspace)
    selectors = macos_selectors(packages)
    if streaming:
        streaming.selectors = selectors
    executables = {}
    standard = []
    for batch, targets, expected in focused_test_batches(
        workspace, packages, harnesses, selectors, platform="macos", unify_packages=unify_packages,
    ):
        flags = package_flags(batch, expected)
        built, binaries = build_all_tests(
            flags, expected, target_flags=targets, manifest_names=manifest_names, package_bins=bins, **options,
            focused_macos=True,
            require_translate_shim=(
                "app" in packages and "app" in batch
                and ("--lib" in targets or any(pkg == "app" for pkg, _ in expected))
            ),
        )
        executables.update(built)
        standard.extend(binaries)
    return executables, standard, selectors


def can_overlap_attached(job, kinds):
    if kinds in (("lib",), ("bin",)) and (job.package, job.target) in MACOS_ATTACHED_COMPATIBLE_TARGETS:
        return True
    return all(job.identity(name).startswith(MACOS_ATTACHED_COMPATIBLE_MODULES) for name in job.names)


class MacosTests(StreamedTests):
    def __init__(self, pool, webkit, listing, workers, native, packages, targets, *, filter_inventory=False):
        super().__init__()
        self.native = native
        self.webkit = webkit
        self.pool = pool
        self.listing = listing
        self.workers = workers
        self.packages = packages
        self.targets = targets
        self.filter_inventory = filter_inventory
        self.executables = {}
        self.attached = None
        self.deferred = [] if MACOS_ATTACHED_HARNESSES.intersection(targets) else None
        self.lanes = {}
        self.streamed = {}
        self.selectors = None
        self.listed = {}
        self.binaries = {}
        self.queue = LibtestQueue(1, cancelled=self.cancelled, note=self.note, gpu=self.gpu)
        self.early = []

    def guard_lane(self, lane):
        return [lambda job=job: self.run(job) for job in lane]

    def run_attached(self, pair):
        wait_for_ffmpeg(self.cancelled)
        output = harness_job(self.executables, pair, cancelled=self.cancelled, note=self.note, gpu=self.gpu)()
        wait_for_result(self.listing.submit(self.run, self.release_deferred))
        return output

    def release_deferred(self):
        pending, self.deferred = self.deferred, None
        queued = []
        for task, *args in pending:
            if task == self.enqueue:
                queued.extend(args[0])
            else:
                task(*args)
        self.enqueue(queued)

    def enqueue(self, jobs):
        if jobs:
            self.queue.add(jobs)
            self.early.extend(self.workers.submit(self.run, self.queue.work) for _ in range(min(2, len(jobs))))

    def stream_lanes(self, pool, commands, pairs):
        for pair in pairs:
            for lane in harness_lanes(commands, [pair], cancelled=self.cancelled, note=self.note, gpu=self.gpu):
                self.streamed.setdefault(pair, []).append((lane, pool.submit(self.run, run_lane, lane)))

    def start(self, pair, executable, kinds):
        if self.deferred is not None and "test" in kinds and pair in self.targets and pair != MACOS_RENDERER_FREE_SCALE:
            self.deferred.append((self.start, pair, executable, kinds))
            return
        if "test" in kinds and pair in self.targets and pair in MACOS_HEADLESS_HARNESSES:
            self.stream_lanes(self.pool, self.executables, [pair])
        elif "test" in kinds and pair == MACOS_APP_HARNESS:
            commands = macos_harness_commands([pair], self.executables)
            _, own, serial, _ = split_macos_harnesses(commands)
            jobs = [harness_job(commands, item, cancelled=self.cancelled, note=self.note, gpu=self.gpu) for item in serial]
            self.lanes[serial[0]] = (serial, self.pool.submit(self.run, run_lane, jobs))
            self.stream_lanes(self.webkit, commands, own)
        else:
            entry = (*pair, kinds, *executable)
            result = macos_libtest_jobs(
                [entry],
                [pair[0]],
                focused=self.selectors is not None,
                selectors=self.selectors,
                cancelled=self.cancelled,
                filter_inventory=self.filter_inventory,
            )
            jobs = result[0]
            if self.deferred is None:
                self.enqueue(jobs)
            else:
                ready, blocked = [], []
                for job in jobs:
                    (ready if can_overlap_attached(job, kinds) else blocked).append(job)
                self.enqueue(ready)
                if blocked:
                    self.deferred.append((self.enqueue, blocked))
            return result

    def linked(self, pair, executable, kinds=("test",)):
        harness = "test" in kinds and pair in self.targets
        if harness:
            if pair in self.executables:
                if self.executables[pair] != executable:
                    raise ValueError(f"conflicting harness binaries for {pair}")
                return
            self.executables[pair] = executable
            if pair in MACOS_ATTACHED_HARNESSES:
                self.attached = self.native.submit(self.run, self.run_attached, pair)
                return
            if pair != MACOS_APP_HARNESS and pair not in MACOS_HEADLESS_HARNESSES:
                return
        elif pair[0] not in self.packages:
            return
        key = (*pair, kinds)
        if self.binaries.setdefault(key, executable) != executable:
            raise ValueError(f"conflicting test binaries for {key}")
        entry = (*key, *executable)
        if entry not in self.listed:
            self.listed[entry] = self.listing.submit(self.run, self.start, pair, executable, kinds)

    def inventory(self, standard, packages, all_tests, selectors):
        results = [wait_for_result(future) for future in self.listed.values()]
        if self.errors:
            raise self.errors[0]
        remaining = [entry for entry in standard if entry not in self.listed]
        jobs, expected, ignored = macos_libtest_jobs(
            remaining,
            packages,
            focused=not all_tests,
            selectors=selectors,
            filter_inventory=self.filter_inventory,
        )
        if self.attached:
            print(wait_for_result(self.attached), end="", flush=True)
        if self.early:
            self.queue.add(jobs)
        for result in results:
            if result is not None:
                chunks, names, skipped = result
                jobs.extend(chunks)
                expected.update(names)
                ignored.update(skipped)
        return jobs, expected, ignored

    def own_lanes(self, commands, pairs):
        lanes = []
        for pair in pairs:
            if pair not in self.streamed:
                lanes.extend(harness_lanes(commands, [pair], cancelled=self.cancelled, note=self.note, gpu=self.gpu))
            else:
                for lane, future in self.streamed[pair]:
                    lanes.append(lane if future.cancel() else [future.result])
        return lanes

    def lane(self, commands, pairs):
        jobs = []
        if pairs[0] in self.lanes:
            lane, future = self.lanes[pairs[0]]
            if pairs[:len(lane)] != lane:
                raise ValueError(f"macOS harness order changed after linking: {lane}")
            if not future.cancel():
                jobs.append(future.result)
                pairs = pairs[len(lane):]
        jobs.extend(harness_job(commands, pair, cancelled=self.cancelled, note=self.note, gpu=self.gpu) for pair in pairs)
        return jobs


def macos_prune_packages(packages, targets, *, all_tests=False):
    if all_tests:
        return set(packages)
    target_set = set(targets)
    prunable = set(packages)
    if "ui" in prunable and not all(("ui", name) in target_set for name in MACOS_HARNESSES["ui"]):
        prunable.discard("ui")
    if "gpui_platform" in prunable and not MACOS_ATTACHED_HARNESSES.issubset(target_set):
        prunable.discard("gpui_platform")
    return prunable


def run_macos(packages, output, *, run_visual=False, run_attached=False, all_tests=False, focused_only=False, **options):
    if all_tests and focused_only:
        raise ValueError("macos: --all-tests and --focused-only cannot both be set")
    targets = expected_macos_harnesses(packages, run_visual=run_visual, run_attached=run_attached)
    cpus = os.cpu_count() or 4
    webkit_lanes = len(MACOS_OWN_LANE_HARNESSES) - 1 + len(MACOS_WEBKIT_NATIVE_PARTS)
    with WorkerPool(max_workers=min(3, max(1, cpus // 2))) as pool, \
            WorkerPool(max_workers=min(webkit_lanes, max(1, cpus // 2))) as webkit, \
            WorkerPool(max_workers=min(2, cpus)) as workers, WorkerPool(max_workers=1) as listing, \
            WorkerPool(max_workers=1) as native:
        streaming = MacosTests(pool, webkit, listing, workers, native, packages, targets, filter_inventory=focused_only)
        try:
            run_macos_tests(packages, output, streaming, all_tests=all_tests, **options)
        except BaseException as error:
            streaming.cancelled.set()
            for started in (native, listing, workers, webkit, pool):
                started.stop()
            cause = streaming.errors[0] if streaming.errors else error
            if (
                streaming.failures and isinstance(cause, (OSError, ValueError, subprocess.SubprocessError))
                and not isinstance(cause, TestFailed)
            ):
                raise ValueError("\n".join([*streaming.failures, str(cause)])) from None
            if streaming.errors:
                raise cause from None
            raise


def run_macos_tests(
    packages,
    output,
    streaming,
    *,
    all_tests=False,
    clippy_target_dir=None,
    macos_clippy=False,
    unify_packages=None,
    prune_stale=False,
):
    targets = streaming.targets
    beside = clippy_target_dir is not None and (os.cpu_count() or 1) >= CLIPPY_BESIDE_BUILD_MIN_CPUS
    linting = start_clippy(packages, clippy_target_dir) if beside else None
    active = set() if prune_stale else None
    try:
        executables, standard, selectors = build_macos_tests(
            packages, targets, all_tests, unify_packages, active, streaming,
        )
    finally:
        if linting is not None:
            failure = sys.exc_info()[0]
            if failure is None:
                finish_clippy(linting)
            else:
                try:
                    finish_clippy(linting, cancel=True)
                except KeyboardInterrupt:
                    if failure is KeyboardInterrupt:
                        raise
    if clippy_target_dir is not None and not beside:
        finish_clippy(start_clippy(packages, clippy_target_dir))
    if streaming.errors:
        raise streaming.errors[0]
    if streaming.listed and not streaming.attached:
        for pair in MACOS_ATTACHED_HARNESSES.intersection(targets):
            streaming.linked(pair, executables[pair])
    jobs, expected, ignored = streaming.inventory(standard, packages, all_tests, selectors)
    selected = {job.identity(name) for job in jobs for name in job.names}

    harnesses = macos_harness_commands(targets, executables)
    for package, target in harnesses:
        expected.add(f"{package}/{target}/@harness")

    headless, own_lane, serial, attached = split_macos_harnesses(harnesses)

    clippy_crates = planner_cfg_helpers().macos_clippy_crates(packages) if macos_clippy and clippy_target_dir is None else []
    macos_linting = None
    foreground_lanes = streaming.own_lanes(harnesses, own_lane)
    if serial:
        foreground_lanes.append(streaming.lane(harnesses, serial))

    cpus = os.cpu_count() or 4
    workers = max(1, cpus - len(foreground_lanes))

    def run_selected(*reserved_lanes):
        early = [future for future in streaming.early if not future.cancel()]
        busy = [future for future in early if not future.done()]
        actual = run_libtest_jobs(
            streaming.queue if streaming.early else jobs, workers=max(0, workers - len(busy)), race_limit=1,
            reserved_lanes=(*reserved_lanes, *busy), cancelled=streaming.cancelled, note=streaming.note, gpu=streaming.gpu,
        ) if jobs else set()
        for future in early:
            wait_for_result(future)
        if actual != selected and not streaming.failures:
            raise ValueError(f"macos: missing {sorted(selected - actual)}, unexpected {sorted(actual - selected)}")
        return actual

    try:
        if clippy_crates:
            macos_linting = start_clippy(clippy_crates)
        if attached and not streaming.attached:
            wait_for_ffmpeg()
            for pair in attached:
                try:
                    run_harness_binary(*harnesses[pair])
                except TestFailed as error:
                    streaming.note(error)
        lanes = foreground_lanes + streaming.own_lanes(harnesses, headless)
        passed = run_lanes([streaming.guard_lane(lane) for lane in lanes], beside=run_selected, reserved=cpus - workers)
        if streaming.errors:
            raise streaming.errors[0]
    finally:
        if macos_linting is not None:
            failure = sys.exc_info()[0]
            if failure is None:
                finish_clippy(macos_linting)
            else:
                try:
                    finish_clippy(macos_linting, cancel=True)
                except KeyboardInterrupt:
                    if failure is KeyboardInterrupt:
                        raise

    if streaming.failures:
        raise TestFailed("\n".join(streaming.failures))
    if prune_stale:
        prune_stale_artifacts(
            active, focused_packages=macos_prune_packages(packages, targets, all_tests=all_tests), test_cache=True,
        )
        try:
            prune_compiler_outputs(target_root() / "debug", test_artifacts=active, macos=True)
        except OSError as error:
            print(f"==> stopped macOS compiler output pruning: {error}", flush=True)
    passed.update(f"{package}/{target}/@harness" for package, target in harnesses)
    result = report(expected, ignored, passed)
    print(
        f"==> macos: {len(result['passed'])} passed (inventory {len(result['expected'])}, "
        f"{len(result['ignored'])} ignored)",
        flush=True,
    )
    output.write_text(json.dumps(result, indent=2) + "\n")


def verify_shards(platform, paths):
    reports = [json.loads(path.read_text()) for path in paths]
    shards = sorted(tuple(report["shard"]) for report in reports)
    count = shards[-1][1] if shards else 0
    if not shards or shards != [(index, count) for index in range(1, count + 1)]:
        raise ValueError(f"{platform}: reports from shards {shards}, not one from each of 1..{count}")
    listings = {tuple(report["listed"]) for report in reports}
    if len(listings) != 1:
        raise ValueError(f"{platform}: the {count} shards listed {len(listings)} different test inventories")
    listed = set(next(iter(listings)))
    runs = Counter(name for report in reports for name in report["passed"])
    twice = sorted(name for name, seen in runs.items() if seen > 1)
    missing = sorted(listed - set(runs))
    unlisted = sorted(set(runs) - listed)
    if twice or missing or unlisted:
        raise ValueError(
            f"{platform}: ran twice {twice[:15]}, never ran {missing[:15]}, not listed {unlisted[:15]}"
        )
    print(f"==> {platform}: all {len(listed)} listed tests passed exactly once across {count} shards", flush=True)


def verify(macos_path, linux_paths=()):
    macos = json.loads(macos_path.read_text())
    linux = [json.loads(path.read_text()) for path in linux_paths]
    if linux:
        verify_shards("linux", linux_paths)

    macos_expected = set(macos["expected"])
    macos_passed = set(macos["passed"])
    linux_expected = {name for shard in linux for name in shard["expected"]}
    linux_passed = {name for shard in linux for name in shard["passed"]}

    if linux_expected != linux_passed:
        raise ValueError(f"linux missed {sorted(linux_expected - linux_passed)}")

    covered = macos_passed | linux_passed
    missing = macos_expected - covered
    if missing:
        raise ValueError(
            f"macOS inventory has {len(missing)} uncovered test(s) not run on Linux or macOS: "
            f"{sorted(missing)[:15]}"
        )

    offloaded = len(macos_expected & linux_passed)
    macos_only = len(macos_expected - linux_passed)
    doctests = sum(shard["doctests"] for shard in linux) if linux else macos["doctests"]
    print(f"Linux passed: {len(linux_passed)} libtests, {doctests} doctests")
    print(f"macOS passed: {len(macos_passed)} tests/harnesses (inventory: {len(macos_expected)})")
    print(
        f"Coverage: {len(covered)}/{len(macos_expected | linux_expected)} passed "
        f"(offloaded to Linux: {offloaded}/{len(macos_expected)}, macOS-only: {macos_only})"
    )


def main():
    sys.stdout.reconfigure(errors="replace", line_buffering=True)
    parser = argparse.ArgumentParser()
    subparsers = parser.add_subparsers(dest="command", required=True)

    subparsers.add_parser("prune-lint")
    subparsers.add_parser("prune-test-programs").add_argument("--keep", action="append", default=[])
    subparsers.add_parser("stage-macos-incremental")
    subparsers.add_parser("stage-windows-incremental").add_argument("profile")
    sticky_cmd = subparsers.add_parser("prune-sticky")
    sticky_cmd.add_argument("root", type=Path)
    sticky_cmd.add_argument("--package-messages", type=Path, nargs=2, default=(), metavar=("APP", "VERIFY"))

    subparsers.add_parser("prune-bundle").add_argument("messages", type=Path)
    release_cmd = subparsers.add_parser("prune-release")
    release_cmd.add_argument("messages", type=Path)
    release_cmd.add_argument("target_dir", type=Path)
    release_cmd.add_argument("profile")
    package_cmd = subparsers.add_parser("prune-package")
    package_cmd.add_argument("messages", type=Path)
    package_cmd.add_argument("target", choices=("x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"))
    package_cmd.add_argument("profile", choices=("ci-package", "release"))

    linux_cmd = subparsers.add_parser("linux")
    linux_cmd.add_argument("report", type=Path)
    linux_cmd.add_argument("--crates", required=True)
    linux_cmd.add_argument("--harnesses", action="store_true")
    linux_cmd.add_argument("--visual", action="store_true")
    linux_cmd.add_argument("--shard", type=parse_shard, default=(1, 1))
    linux_cmd.add_argument("--unify-crates", default="")
    linux_cmd.add_argument("--prune-stale-executables", action="store_true")
    linux_cmd.add_argument("--archive", type=Path)

    linux_build_cmd = subparsers.add_parser("linux-build")
    linux_build_cmd.add_argument("out_dir", type=Path)
    linux_build_cmd.add_argument("--crates", required=True)
    linux_build_cmd.add_argument("--harnesses", action="store_true")
    linux_build_cmd.add_argument("--visual", action="store_true")
    linux_build_cmd.add_argument("--unify-crates", default="")
    linux_build_cmd.add_argument("--prune-stale-executables", action="store_true")

    windows_cmd = subparsers.add_parser("windows")
    windows_cmd.add_argument("report", type=Path)
    windows_cmd.add_argument("--crates", required=True)
    windows_cmd.add_argument("--harnesses", nargs="?", const="all", choices=("all", "focused", "mixed", "platform"))
    windows_cmd.add_argument("--portable-crates", default="")
    windows_source = windows_cmd.add_mutually_exclusive_group()
    windows_source.add_argument("--archive", type=Path)
    windows_source.add_argument("--in-place", action="store_true")
    windows_cmd.add_argument("--gpui-windows-checks", action="store_true")

    windows_build_cmd = subparsers.add_parser("windows-build")
    windows_build_cmd.add_argument("out_dir", type=Path)
    windows_build_cmd.add_argument("--crates", required=True)
    windows_build_cmd.add_argument("--harnesses", nargs="?", const="all", choices=("all", "focused", "mixed", "platform"))
    windows_build_cmd.add_argument("--portable-crates", default="")
    windows_build_cmd.add_argument("--in-place", action="store_true")
    for command in (windows_cmd, windows_build_cmd):
        command.add_argument("--unify-crates", default="")
        command.add_argument("--prune-stale-executables", action="store_true")
        command.add_argument("--full-windows", action="store_true")

    selectors_cmd = subparsers.add_parser("macos-selectors")
    selectors_cmd.add_argument("output", type=Path)
    selectors_cmd.add_argument("--crates", required=True)

    win_selectors_cmd = subparsers.add_parser("windows-selectors")
    win_selectors_cmd.add_argument("output", type=Path)
    win_selectors_cmd.add_argument("--crates", required=True)
    win_selectors_cmd.add_argument("--portable-crates", default="")

    macos_cmd = subparsers.add_parser("macos")
    macos_cmd.add_argument("report", type=Path)
    macos_cmd.add_argument("--crates", required=True)
    macos_mode = macos_cmd.add_mutually_exclusive_group()
    macos_mode.add_argument("--all-tests", action="store_true")
    macos_mode.add_argument("--focused-only", action="store_true")
    macos_cmd.add_argument("--visual", action="store_true")
    macos_cmd.add_argument("--attached", action="store_true")
    macos_cmd.add_argument("--clippy-target-dir", type=Path)
    macos_cmd.add_argument("--macos-clippy", action="store_true")
    macos_cmd.add_argument("--unify-crates", default="")
    macos_cmd.add_argument("--prune-stale-executables", action="store_true")

    for platform in ("linux", "windows"):
        subparsers.add_parser(f"verify-{platform}").add_argument("reports", type=Path, nargs="+")

    verify_cmd = subparsers.add_parser("verify")
    verify_cmd.add_argument("--macos", type=Path, required=True)
    verify_cmd.add_argument("--linux", type=Path, nargs="+", default=[])

    args = parser.parse_args()
    if args.command == "windows" and os.name == "nt" and TEST_DEADLINE.end is not None:
        contain_windows_shard()
    os.chdir(REPO)
    with heartbeat():
        dispatch(args)


def dispatch(args):
    if args.command == "prune-lint":
        prune_stale_artifacts(set(), cutoff=time.time() - 86400)
        require_incremental("Clippy")
        stage_incremental("clippy-incremental", CLIPPY_INCREMENTAL_UNITS)
    elif args.command == "prune-test-programs":
        prune_test_programs(target_root() / "debug", args.keep)
    elif args.command == "stage-macos-incremental":
        require_incremental("The macOS test build")
        staged = stage_incremental("macos-incremental", MACOS_INCREMENTAL_UNITS)
        if not staged:
            print("==> built none of the slowest crates, so this run saves no Cargo cache", flush=True)
        if output := os.environ.get("GITHUB_OUTPUT"):
            with open(output, "a") as file:
                file.write(f"staged={str(staged).lower()}\n")
    elif args.command == "stage-windows-incremental":
        units = WINDOWS_TEST_INCREMENTAL_UNITS if args.profile == "debug" else WINDOWS_INCREMENTAL_UNITS
        stage_incremental("windows-incremental", units, args.profile, time.time() - 2 * 86400)
    elif args.command == "prune-sticky":
        prune_sticky(args.root, package_messages=args.package_messages)
    elif args.command == "prune-bundle":
        prune_bundle(args.messages)
    elif args.command == "prune-release":
        prune_release(args.messages, args.target_dir, args.profile)
    elif args.command == "prune-package":
        prune_package(args.messages, args.target, args.profile)
    elif args.command == "linux":
        run_linux(
            [c for c in args.crates.split(",") if c],
            args.report.resolve(),
            run_harnesses=args.harnesses,
            run_visual=args.visual,
            shard=args.shard,
            unify_packages=[c for c in args.unify_crates.split(",") if c] or None,
            prune_stale=args.prune_stale_executables,
            archive=args.archive.resolve() if args.archive else None,
        )
    elif args.command == "linux-build":
        build_linux_tests(
            [c for c in args.crates.split(",") if c],
            args.out_dir.resolve(),
            run_harnesses=args.harnesses,
            run_visual=args.visual,
            unify_packages=[c for c in args.unify_crates.split(",") if c] or None,
            prune_stale=args.prune_stale_executables,
        )
    elif args.command == "windows" and args.in_place:
        with keep_crash_dumps():
            run_windows_in_place(
                [c for c in args.crates.split(",") if c],
                args.report.resolve(),
                portable_packages=[c for c in args.portable_crates.split(",") if c],
                run_harnesses=args.harnesses,
                gpui_windows_checks=args.gpui_windows_checks,
                unify_packages=[c for c in args.unify_crates.split(",") if c] or None,
                prune_stale=args.prune_stale_executables,
                full_windows=args.full_windows,
            )
    elif args.command == "windows":
        if args.unify_crates or args.prune_stale_executables or args.full_windows:
            raise ValueError("--unify-crates, --prune-stale-executables and --full-windows need --in-place")
        run_windows(
            [c for c in args.crates.split(",") if c],
            args.report.resolve(),
            portable_packages=[c for c in args.portable_crates.split(",") if c],
            run_harnesses=args.harnesses,
            archive=args.archive.resolve() if args.archive else None,
            gpui_windows_checks=args.gpui_windows_checks,
        )
    elif args.command == "windows-build":
        build_windows_tests(
            [c for c in args.crates.split(",") if c],
            args.out_dir.resolve(),
            portable_packages=[c for c in args.portable_crates.split(",") if c],
            run_harnesses=args.harnesses,
            unify_packages=[c for c in args.unify_crates.split(",") if c] or None,
            prune_stale=args.prune_stale_executables,
            full_windows=args.full_windows,
            in_place=args.in_place,
        )
    elif args.command == "macos-selectors":
        packages = [c for c in args.crates.split(",") if c]
        selectors = focused_selectors(packages, "macos", MACOS_ONLY_TEST_CRATES)
        temp = args.output.with_suffix(".part")
        temp.write_text(json.dumps([os.environ["GITHUB_SHA"], selectors], default=sorted))
        temp.replace(args.output)
    elif args.command == "windows-selectors":
        packages = [c for c in args.crates.split(",") if c]
        portable = [c for c in args.portable_crates.split(",") if c]
        selectors = focused_selectors(packages, "windows", WINDOWS_ONLY_TEST_CRATES | set(portable))
        temp = args.output.with_suffix(".part")
        temp.write_text(json.dumps([os.environ["GITHUB_SHA"], sorted(portable), selectors], default=sorted))
        temp.replace(args.output)
    elif args.command == "macos":
        run_macos(
            [c for c in args.crates.split(",") if c],
            args.report.resolve(),
            all_tests=args.all_tests,
            focused_only=args.focused_only,
            run_visual=args.visual,
            run_attached=args.attached,
            clippy_target_dir=args.clippy_target_dir.resolve() if args.clippy_target_dir else None,
            macos_clippy=args.macos_clippy,
            unify_packages=[c for c in args.unify_crates.split(",") if c] or None,
            prune_stale=args.prune_stale_executables,
        )
    elif args.command.startswith("verify-"):
        verify_shards(args.command.removeprefix("verify-"), [path.resolve() for path in args.reports])
    else:
        verify(args.macos.resolve(), [path.resolve() for path in args.linux])


if __name__ == "__main__":
    arm_watchdog(TEST_DEADLINE)
    try:
        main()
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        sys.exit(failure_message(error))
