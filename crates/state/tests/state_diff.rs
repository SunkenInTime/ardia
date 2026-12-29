#[path = "state_diff/harness.rs"]
mod harness;

use harness::{at, no_entries, ops, run, run_batch, table_ops};
use serde_json::json;

#[test]
fn every_op_in_the_table_has_a_rust_mapping() {
    let replay = harness::Replay::start(no_entries);
    for name in table_ops() {
        let mapped = replay.action(&json!({ "op": name }));
        assert!(mapped.is_ok(), "{name} has no Rust mapping");
    }
}

#[test]
#[ignore = "@mantrakp04 until 2027-02-28: opt-in, driven by tests/state_diff/fuzz.mjs with STATE_DIFF_IN and STATE_DIFF_OUT, #4901"]
fn replay_batch() {
    let input = std::env::var("STATE_DIFF_IN").expect("STATE_DIFF_IN");
    let output = std::env::var("STATE_DIFF_OUT").expect("STATE_DIFF_OUT");
    let text = std::fs::read_to_string(input).expect("batch file");
    std::fs::write(output, run_batch(&text, no_entries)).expect("write output");
}

#[test]
fn a_fresh_window_projects_one_tab() {
    let steps = run(&ops("[]"), no_entries);
    assert_eq!(at(&steps, 0, "windows.0.order"), &json!({ "p0": ["t0"] }));
    assert_eq!(at(&steps, 0, "windows.0.active"), &json!("t0"));
}

#[test]
fn closing_the_last_awake_tab_beside_a_discarded_tab_keeps_the_window() {
    let steps = run(
        &ops(r#"[
            {"op":"newTab","w":"w0","bg":false,"opener":"t0","url":"https://news.test/"},
            {"op":"sleep","t":"t0"}
        ]"#),
        no_entries,
    );
    assert_eq!(at(&steps, 2, "windows.0.close"), &json!("t0"));
}

#[test]
fn creating_a_split_keeps_focus_and_pane_order() {
    let steps = run(
        &ops(r#"[
            {"op":"newTab","w":"w0","bg":true,"opener":null,"url":"https://n0.test/"},
            {"op":"split","ts":["t1","t0"]}
        ]"#),
        no_entries,
    );
    assert_eq!(at(&steps, 2, "windows.0.active"), &json!("t0"));
    assert_eq!(
        at(&steps, 2, "windows.0.order"),
        &json!({ "p0": ["t1", "t0"] })
    );
}

#[test]
fn numbered_tabs_give_a_collapsed_group_its_header_stop() {
    let steps = run(
        &ops(r#"[
            {"op":"group","ts":["t0"],"pinned":false},
            {"op":"newTab","w":"w0","bg":true,"opener":"t0","url":"https://n0.test/"},
            {"op":"collapse","g":"g0","on":true}
        ]"#),
        no_entries,
    );
    assert_eq!(at(&steps, 3, "windows.0.numbered.0"), &json!("t1"));
    assert_eq!(at(&steps, 3, "windows.0.numbered.1"), &json!("t0"));
}

#[test]
fn numbered_tabs_count_a_collapsed_group_header_and_kept_row() {
    let steps = run(
        &ops(r#"[
            {"op":"group","ts":["t0"],"pinned":true},
            {"op":"collapse","g":"g0","on":true},
            {"op":"newTab","w":"w0","bg":true,"opener":"t0","url":"https://n0.test/"}
        ]"#),
        no_entries,
    );
    assert_eq!(
        at(&steps, 3, "windows.0.numbered"),
        &json!(["t0", "t0", "t1", "t0", "t0", "t0", "t0", "t0", "t0", "t1"])
    );
}

#[test]
fn a_tab_opened_from_a_grouped_tab_sits_beside_its_opener() {
    let steps = run(
        &ops(r#"[
            {"op":"newTab","w":"w0","bg":true,"opener":"t0","url":"https://a.test/"},
            {"op":"group","ts":["t0","t1"],"pinned":false},
            {"op":"newTab","w":"w0","bg":false,"opener":"t0","url":"https://c.test/"}
        ]"#),
        no_entries,
    );
    assert_eq!(at(&steps, 3, "groups.g0.tabs"), &json!(["t0", "t2", "t1"]));
}

#[test]
fn added_tabs_go_to_the_end_of_the_group() {
    let steps = run(
        &ops(r#"[
            {"op":"newTab","w":"w0","bg":false,"opener":"t0","url":"https://n0.test/"},
            {"op":"group","ts":["t1"],"pinned":false},
            {"op":"addToGroup","g":"g0","ts":["t1","t0"]}
        ]"#),
        no_entries,
    );
    assert_eq!(at(&steps, 3, "groups.g0.tabs"), &json!(["t1", "t0"]));
}

#[test]
fn adding_a_pinned_tab_to_a_group_leaves_it_pinned() {
    let steps = run(
        &ops(r#"[
            {"op":"newTab","w":"w0","bg":true,"opener":"t0","url":"https://n0.test/"},
            {"op":"group","ts":["t0"],"pinned":false},
            {"op":"pin","t":"t1","as":"tile"},
            {"op":"addToGroup","g":"g0","ts":["t1","t0"]}
        ]"#),
        no_entries,
    );
    assert_eq!(at(&steps, 4, "tabs.t1.pin"), &json!("tile"));
    assert_eq!(at(&steps, 4, "groups.g0.tabs"), &json!(["t0"]));
}

#[test]
fn a_new_pinned_row_goes_above_pinned_groups() {
    let steps = run(
        &ops(r#"[
            {"op":"group","ts":["t0"],"pinned":true},
            {"op":"newTab","w":"w0","bg":true,"opener":null,"url":"https://a.test/"},
            {"op":"pin","t":"t1","as":"row"}
        ]"#),
        no_entries,
    );
    assert_eq!(
        at(&steps, 3, "windows.0.order"),
        &json!({ "p0": ["t1", "t0"] })
    );
}

#[test]
fn a_new_window_after_a_drop_into_another_profile_opens_in_the_remembered_profile() {
    let steps = run(
        &ops(r#"[
            {"op":"createProfile"},
            {"op":"dropInProfile","ts":["t0"],"p":"p1","lane":"row","g":null,"before":"t0"},
            {"op":"closeWindow","w":"w0"},
            {"op":"openWindow","url":"https://news.test/"}
        ]"#),
        no_entries,
    );
    assert_eq!(at(&steps, 4, "windows.0.profile"), &json!("p0"));
}

#[test]
fn grouping_tabs_from_two_windows_does_nothing() {
    let steps = run(
        &ops(r#"[
            {"op":"openWindow","url":"https://chat.test/"},
            {"op":"group","ts":["t0","t1"],"pinned":false}
        ]"#),
        no_entries,
    );
    assert_eq!(at(&steps, 2, "groups"), &json!({}));
}

#[test]
fn a_live_folder_tab_inside_a_group_is_a_stop() {
    let steps = run(
        &ops(r#"[
            {"op":"group","ts":["t0"],"pinned":false},
            {"op":"newTab","w":"w0","bg":false,"opener":"t0","url":"https://n0.test/"},
            {"op":"live","t":"t0","folder":"f0"}
        ]"#),
        no_entries,
    );
    assert_eq!(at(&steps, 3, "windows.0.next"), &json!("t0"));
}

#[test]
fn a_foreground_child_resets_the_opener_family() {
    let steps = run(
        &ops(r#"[
            {"op":"newTab","w":"w0","bg":false,"opener":"t0","url":"https://docs.test/"},
            {"op":"newTab","w":"w0","bg":false,"opener":"t0","url":"https://n0.test/"},
            {"op":"newTab","w":"w0","bg":true,"opener":"t0","url":"https://n1.test/"}
        ]"#),
        no_entries,
    );
    assert_eq!(
        at(&steps, 3, "windows.0.order"),
        &json!({ "p0": ["t0", "t2", "t3", "t1"] })
    );
}

#[test]
fn closing_the_active_group_picks_the_old_successor() {
    let steps = run(
        &ops(r#"[
            {"op":"newTab","w":"w0","bg":true,"opener":null,"url":"https://chat.test/"},
            {"op":"group","ts":["t1"],"pinned":false},
            {"op":"newTab","w":"w0","bg":true,"opener":"t0","url":"https://chat.test/"},
            {"op":"prev","w":"w0"},
            {"op":"closeGroup","g":"g0"}
        ]"#),
        no_entries,
    );
    assert_eq!(at(&steps, 5, "windows.0.active"), &json!("t2"));
}
