use std::cell::Cell;

use serde_json::json;
use state::actions::Action;
use state::settings::SettingsPatch;

use super::{Broken, Invariant, Lab, LabOptions, Scenario, expect_only, explore};

pub(super) struct ControlQuitRun {
    user_turned_off: Cell<bool>,
    on_at_quit: Cell<Option<bool>>,
}

fn set_control(lab: &Lab, on: bool) {
    let _ = lab.app.dispatch_action(Action::UpdateSettings {
        patch: SettingsPatch::new().set("cliControl", on),
        from_sync: false,
    });
}

fn control_quit_start(fails: bool) -> (Lab, ControlQuitRun) {
    let lab = Lab::new(LabOptions::default());
    lab.engine.set_service_handler("ac_cli_control", move |_, args| {
        let on = args["on"] == json!(true);
        Ok(match (on, fails) {
            (true, true) => {
                json!({ "state": "off", "connections": 0, "reason": "Address already in use", "generation": 2 })
            }
            (true, false) => json!({ "state": "on", "connections": 0, "generation": 2 }),
            (false, _) => json!({ "state": "off", "connections": 0, "generation": 3 }),
        })
    });
    lab.engine.gate().hold_services(&["ac_cli_control"]);
    set_control(&lab, true);
    lab.settle();
    (
        lab,
        ControlQuitRun {
            user_turned_off: Cell::new(false),
            on_at_quit: Cell::new(None),
        },
    )
}

fn control_quit_check(lab: &Lab, run: &ControlQuitRun, at_end: bool) -> Vec<Broken> {
    if !at_end || run.user_turned_off.get() {
        return Vec::new();
    }
    let on = lab.state().settings.cli_control;
    if !on && run.on_at_quit.get() == Some(true) {
        return vec![Broken::new(
            Invariant::UserSettingKept,
            "a Program Control reply that arrived after quit began turned the saved setting off",
        )];
    }
    Vec::new()
}

fn program_control_quit(fails: bool) -> Scenario<ControlQuitRun> {
    Scenario {
        name: if fails {
            "program_control.rs start fails while quitting"
        } else {
            "program_control.rs start answered while quitting"
        },
        start: if fails {
            || control_quit_start(true)
        } else {
            || control_quit_start(false)
        },
        injections: vec![
            ("quit", |lab, run| {
                run.on_at_quit.set(Some(lab.state().settings.cli_control));
                lab.quit();
            }),
            ("user turns Program Control off", |lab, run| {
                run.user_turned_off.set(true);
                set_control(lab, false);
            }),
        ],
        max_injections: 2,
        cancels: true,
        check: control_quit_check,
    }
}

#[test]
fn class5_program_control_reply_while_quitting() {
    let report = explore(&program_control_quit(false));
    expect_only(&report, &[]);
}

#[test]
fn class5_program_control_failure_while_quitting() {
    let report = explore(&program_control_quit(true));
    expect_only(&report, &[]);
}
