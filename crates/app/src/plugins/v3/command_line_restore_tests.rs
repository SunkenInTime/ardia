use std::sync::atomic::AtomicBool;

use super::*;
use crate::plugins::v3::grants::{GRANTS_FILE, GRANTS_FOLDER};
use crate::plugins::v3::safe_mode::SafeModeReason;

fn off_by_a_failed_launch(name: &'static str) -> Machine {
    let mut machine = Machine::with_command_line_on(name);
    machine.quit();
    *machine.answer.lock() = Answer::Refuses(PUBLISH);
    machine.launch();
    machine.trace("off by the app's own choice");
    assert!(!machine.setting_on());
    *machine.answer.lock() = Answer::Starts;
    machine
}

fn asked(machine: &Machine) -> Vec<bool> {
    machine.run().asked.lock().clone()
}

#[test]
fn a_failure_turns_control_off_for_the_rest_of_the_run_and_only_then() {
    for reason in [STOPPED, LISTEN, PUBLISH, POLICY] {
        let mut machine = Machine::with_command_line_on("off for the rest of the run");
        let before = asked(&machine).len();
        machine.engine_says("off", 0, Some(reason));
        machine.trace(reason);
        assert!(!machine.setting_on(), "{reason}");
        machine.bench.manager.disable(CONTROL_PLUGIN);
        machine.bench.manager.enable(CONTROL_PLUGIN).unwrap();
        machine.pump();
        assert!(
            !asked(&machine)[before..].contains(&true),
            "{reason}: a plugin restart asked the engine again"
        );
        machine.quit();
        machine.launch();
        machine.assert_on("launched after the failure");
    }
}

#[test]
fn remote_debugging_switched_on_by_the_person_is_left_alone_until_they_switch_it_off() {
    for folder in ["Chromium", "User Data"] {
        let mut machine = Machine::with_command_line_on("remote debugging");
        machine.engine_says("off", 0, Some(STOPPED));
        machine.quit();
        let engine = machine.bench.data.join(folder);
        std::fs::create_dir_all(&engine).unwrap();
        let state = engine.join("Local State");
        let switched = |on: bool| {
            json!({ "devtools": { "remote_debugging": { "user-enabled": on } } }).to_string()
        };
        std::fs::write(&state, switched(true)).unwrap();
        for _ in 0..2 {
            assert_not_restored(&mut machine, "remote debugging is on");
            machine.quit();
        }
        std::fs::write(&state, switched(false)).unwrap();
        machine.launch();
        machine.assert_on("remote debugging was switched off");
        machine.engine_says("off", 0, Some(STOPPED));
        machine.quit();
        std::fs::write(&state, switched(true)).unwrap();
        assert_not_restored(&mut machine, "remote debugging is on again");
        machine.person_turns_it_on();
        machine.assert_on("the person turned Command Line on again");
    }
}

#[test]
fn an_unreadable_engine_state_does_not_keep_control_off() {
    for text in [
        "{",
        "[]",
        r#"{"devtools":{"remote_debugging":{"user-enabled":"yes"}}}"#,
    ] {
        let mut machine = off_by_a_failed_launch("engine state unreadable");
        machine.quit();
        let engine = machine.bench.data.join("Chromium");
        std::fs::create_dir_all(&engine).unwrap();
        std::fs::write(engine.join("Local State"), text).unwrap();
        machine.launch();
        machine.assert_on(text);
    }
}

#[test]
fn a_managed_computer_never_opens_control_at_later_launches() {
    let mut machine = Machine::with_command_line_on("managed");
    *machine.answer.lock() = Answer::Refuses(POLICY);
    machine.quit();
    machine.launch();
    assert!(!machine.setting_on());
    for launch in 0..3 {
        machine.quit();
        if launch == 2 {
            machine.pinned_build = build("rebuilt");
        }
        machine.launch_without_plugins();
        let opened = Arc::new(AtomicBool::new(false));
        let seen = opened.clone();
        machine.run().app.store().on_commit(move |state| {
            seen.fetch_or(state.settings.cli_control, Ordering::SeqCst);
        });
        machine.plugins_arrive();
        machine.trace("a managed launch");
        assert!(
            asked(&machine).contains(&true),
            "the engine decides at every launch"
        );
        assert!(
            !opened.load(Ordering::SeqCst),
            "launch {launch}: control opened before the engine refused it"
        );
    }
}

#[test]
fn control_opens_only_after_the_engine_accepted_and_a_stop_meanwhile_wins() {
    for stopped in [false, true] {
        let mut machine = off_by_a_failed_launch("the engine is still answering");
        machine.quit();
        machine.launch_without_plugins();
        let engine = machine.run().engine.clone();
        engine.gate().hold_services(&["ac_cli_control"]);
        machine.plugins_arrive();
        assert!(!machine.setting_on(), "control opened before the answer");
        if stopped {
            machine.run().app.stop_program_control_now();
            machine.pump();
        }
        engine.gate().stop_holding();
        engine.gate().release_all();
        machine.pump();
        machine.trace("the engine answered");
        assert_eq!(machine.setting_on(), !stopped);
        assert_eq!(asked(&machine).last(), Some(&!stopped));
    }
}

fn assert_not_restored(machine: &mut Machine, why: &str) {
    machine.launch();
    machine.trace(why);
    assert!(!machine.setting_on(), "{why}: control was restored");
    assert!(
        !asked(machine).contains(&true),
        "{why}: the engine was asked to start"
    );
}

#[test]
fn a_missing_or_damaged_approval_never_restores_control() {
    for damage in [None, Some("{\"version\":1,\"plugins\":{\"cli\":")] {
        let mut machine = off_by_a_failed_launch("approval lost");
        let grants = machine.bench.data.join(GRANTS_FOLDER).join(GRANTS_FILE);
        machine.quit();
        std::fs::remove_file(&grants).unwrap();
        if let Some(text) = damage {
            std::fs::write(&grants, text).unwrap();
        }
        assert_not_restored(&mut machine, "the approval is missing or damaged");
    }
}

#[test]
fn a_tampered_plugin_never_restores_control() {
    let mut machine = off_by_a_failed_launch("tampered");
    let program = machine
        .bench
        .manager
        .official_root()
        .join(CONTROL_PLUGIN)
        .join("bin")
        .join(program_file("ardia"));
    machine.quit();
    std::fs::write(program, script("tampered")).unwrap();
    assert_not_restored(&mut machine, "the installed copy was changed");
    assert!(!machine.bench.manager.is_running(CONTROL_PLUGIN));
}

#[test]
fn a_build_ardia_never_pinned_never_restores_control() {
    let mut machine = off_by_a_failed_launch("not pinned");
    let receipts = crate::plugins::v3::official::receipts_path(&machine.bench.data);
    machine.quit();
    std::fs::remove_file(receipts).unwrap();
    assert_not_restored(&mut machine, "the copy has no receipt from Ardia");
}

fn switch_remote_debugging_on(machine: &Machine) {
    let engine = machine.bench.data.join("Chromium");
    std::fs::create_dir_all(&engine).unwrap();
    let state = json!({ "devtools": { "remote_debugging": { "user-enabled": true } } });
    std::fs::write(engine.join("Local State"), state.to_string()).unwrap();
}

fn assert_stays_off_after(what: &'static str, change: impl FnOnce(&Machine)) {
    let mut machine = off_by_a_failed_launch(what);
    machine.change_while_the_engine_answers(|machine| {
        assert_eq!(asked(machine), [true], "{what}: the engine is still asked");
        change(machine);
    });
    let line = machine.trace("the engine answered after the change");
    assert!(!machine.setting_on(), "control was switched on. {line}");
    assert_eq!(
        asked(&machine),
        [true, false],
        "the engine's server was left running. {line}"
    );
}

#[test]
fn a_plugin_changed_while_the_engine_answers_never_gets_control() {
    assert_stays_off_after("changed while the engine answers", |machine| {
        let folder = machine.bench.manager.official_root().join(CONTROL_PLUGIN);
        let program = folder.join("bin").join(program_file("ardia"));
        std::fs::write(program, script("changed")).unwrap();
    });
}

#[test]
fn a_plugin_removed_while_the_engine_answers_never_gets_control() {
    assert_stays_off_after("removed while the engine answers", |machine| {
        machine
            .bench
            .manager
            .uninstall_official(CONTROL_PLUGIN)
            .unwrap();
    });
}

#[test]
fn an_approval_withdrawn_while_the_engine_answers_never_gets_control() {
    assert_stays_off_after("approval withdrawn while the engine answers", |machine| {
        let enabled = ui::plugins::disclosure::AccessToggle::Enabled;
        machine
            .bench
            .manager
            .set_grant(CONTROL_PLUGIN, enabled, false)
            .unwrap();
    });
}

#[test]
fn safe_mode_entered_while_the_engine_answers_keeps_control_off() {
    assert_stays_off_after("safe mode while the engine answers", |machine| {
        machine
            .bench
            .manager
            .enter_safe_mode(SafeModeReason::Inspector);
    });
}

#[test]
fn remote_debugging_switched_on_while_the_engine_answers_is_left_alone() {
    assert_stays_off_after(
        "remote debugging while the engine answers",
        switch_remote_debugging_on,
    );
}

#[test]
fn a_server_taken_or_refused_before_control_is_saved_keeps_it_off() {
    for reason in [STOPPED, POLICY] {
        assert_stays_off_after(reason, |machine| {
            machine.engine_says("off", 0, Some(reason))
        });
    }
}

#[test]
fn a_server_taken_while_it_starts_is_not_taken_back() {
    let mut machine = off_by_a_failed_launch("server taken while it starts");
    machine.quit();
    *machine.answer.lock() = Answer::Refuses(STOPPED);
    machine.launch();
    let line = machine.trace("the engine said its server stopped");
    assert!(!machine.setting_on(), "{line}");
    assert_eq!(asked(&machine), [true], "{line}");
}

#[test]
fn a_person_turning_it_on_while_the_engine_answers_keeps_it_on() {
    let mut machine = off_by_a_failed_launch("turned on while the engine answers");
    machine.change_while_the_engine_answers(Machine::person_turns_it_on);
    machine.assert_on("the person turned it on during the wait");
    assert!(
        machine
            .run()
            .app
            .store()
            .snapshot()
            .settings_meta
            .chosen_here("cliControl")
    );
}

#[test]
fn quitting_while_the_engine_answers_restores_control_at_the_next_launch() {
    let mut machine = off_by_a_failed_launch("quitting while the engine answers");
    machine.change_while_the_engine_answers(|machine| machine.run().app.hold_for_quit());
    machine.trace("the engine answered while Ardia was quitting");
    machine.quit();
    machine.launch();
    machine.assert_on("launched after quitting during the wait");
}

#[test]
fn a_settings_change_never_hides_a_server_taken_while_the_engine_answers() {
    for reason in [STOPPED, POLICY] {
        assert_stays_off_after(reason, |machine| {
            machine.engine_says("off", 0, Some(reason));
            machine.change_another_setting();
        });
    }
}

#[test]
fn a_second_restore_never_hides_a_server_taken_while_the_engine_answers() {
    for reason in [STOPPED, POLICY] {
        assert_stays_off_after(reason, |machine| {
            machine.engine_says("off", 0, Some(reason));
            assert!(machine.updated_while_running("updated during the wait"));
        });
    }
}

#[test]
fn a_second_restore_joins_the_one_that_waits_and_control_stays_on() {
    let mut machine = off_by_a_failed_launch("second restore while the engine answers");
    machine.change_while_the_engine_answers(|machine| {
        assert!(machine.updated_while_running("updated during the wait"));
        assert_eq!(asked(machine), [true], "the engine was asked twice at once");
    });
    machine.assert_on("the engine answered after the update");
    assert_eq!(
        asked(&machine),
        [true, true],
        "control was asked for and then saved, and never told to stop"
    );
}

#[test]
fn an_engine_that_gives_no_answer_keeps_control_off_until_a_launch_that_gets_one() {
    let mut machine = off_by_a_failed_launch("no answer to the restore");
    machine.quit();
    *machine.answer.lock() = Answer::NoReply;
    machine.launch();
    let line = machine.trace("the engine gave no answer");
    assert!(!machine.setting_on(), "no answer turned control on. {line}");
    assert_eq!(asked(&machine), [true, false], "{line}");
    machine.engine_says("on", 0, None);
    let line = machine.trace("the engine's server started late");
    assert!(
        !machine.setting_on(),
        "a late start turned control on. {line}"
    );
    let meta = machine.run().app.store().snapshot().settings_meta.clone();
    assert!(!meta.chosen_here("cliControl"), "{line}");
    *machine.answer.lock() = Answer::Starts;
    machine.quit();
    machine.launch();
    machine.assert_on("launched with an engine that answers");
}

fn restore_ends_without_control(machine: &mut Machine, ending: &str) {
    machine.quit();
    *machine.answer.lock() = match ending {
        "no answer" => Answer::NoReply,
        "refused" => Answer::Refuses(POLICY),
        "taken" => Answer::Refuses(STOPPED),
        _ => Answer::Starts,
    };
    if ending == "taken during the wait" {
        machine.launch();
        machine.engine_says("off", 0, Some(PUBLISH));
        machine.change_while_the_engine_answers(|machine| {
            machine.engine_says("off", 0, Some(STOPPED));
        });
    } else {
        machine.launch();
    }
    machine.trace(ending);
    assert!(!machine.setting_on(), "{ending}");
    *machine.answer.lock() = Answer::Starts;
}

const ENDINGS: [&str; 4] = ["no answer", "refused", "taken", "taken during the wait"];

#[test]
fn a_restore_that_ended_without_control_is_final_until_the_next_launch() {
    for ending in ENDINGS {
        let mut machine = off_by_a_failed_launch("final for this run");
        restore_ends_without_control(&mut machine, ending);
        let before = asked(&machine);
        let still_off = |machine: &Machine, what: &str| {
            let line = machine.trace(what);
            assert!(!machine.setting_on(), "{ending}: control came on. {line}");
            assert_eq!(asked(machine), before, "{ending}: asked again. {line}");
        };
        machine.plugin_restarts();
        still_off(&machine, "the plugin restarted");
        machine
            .bench
            .manager
            .enter_safe_mode(SafeModeReason::Inspector);
        machine.bench.manager.exit_safe_mode().unwrap();
        machine.pump();
        still_off(&machine, "safe mode was entered and left");
        assert!(machine.updated_while_running("updated in the same run"));
        still_off(&machine, "the plugin was updated");
        machine.update_in_settings("updated in Settings");
        still_off(&machine, "the plugin was updated in Settings");
        assert!(machine.bench.manager.is_running(CONTROL_PLUGIN));
        machine.quit();
        if ending == "refused" {
            *machine.answer.lock() = Answer::Refuses(POLICY);
            machine.launch();
            machine.trace("the policy still refuses it");
            assert!(!machine.setting_on());
            *machine.answer.lock() = Answer::Starts;
            machine.quit();
        }
        machine.launch();
        machine.assert_on("the next launch");
    }
}

#[test]
fn a_person_switching_it_on_after_a_restore_ended_gets_control_at_once() {
    for ending in ENDINGS {
        for in_plugins in [true, false] {
            let mut machine = off_by_a_failed_launch("the person switches it on");
            restore_ends_without_control(&mut machine, ending);
            if in_plugins {
                machine.person_turns_it_on();
            } else {
                machine.run().app.set_control_by_user(true);
                machine.pump();
            }
            machine.assert_on(ending);
            let meta = machine.run().app.store().snapshot().settings_meta.clone();
            assert!(meta.chosen_here("cliControl"), "{ending}");
        }
    }
}

#[test]
fn a_plugin_restart_after_a_good_answer_leaves_control_on() {
    let mut machine = off_by_a_failed_launch("restart after a good answer");
    machine.quit();
    machine.launch();
    machine.assert_on("the engine answered");
    let before = asked(&machine).len();
    machine.plugin_restarts();
    machine.assert_on("the plugin restarted");
    assert!(
        !asked(&machine)[before..].contains(&false),
        "the engine was told to stop"
    );
}

#[test]
fn a_reload_before_the_main_thread_handles_an_update_keeps_the_restore() {
    for automatic in [false, true] {
        let mut machine = off_by_a_failed_launch("reload after a background update");
        machine.pinned_build = build("updated");
        machine.serve_pinned_build();
        let manager = Arc::clone(&machine.bench.manager);
        let before = asked(&machine);
        std::thread::spawn(move || {
            if automatic {
                let outcomes = manager.update_officials_at_start();
                assert_eq!(outcomes.get(CONTROL_PLUGIN), Some(&Ok(())));
            } else {
                manager
                    .deliver_official(CONTROL_PLUGIN, manager.official_download().as_ref())
                    .unwrap()
                    .expect("an update was due");
            }
            manager.reload(CONTROL_PLUGIN).unwrap();
        })
        .join()
        .unwrap();
        assert_eq!(asked(&machine), before);
        machine.pump();
        machine.assert_on("the updated plugin restarted before the main thread ran");
        assert_eq!(asked(&machine)[before.len()..], [true, true]);
        machine.quit();
        machine.launch();
        machine.assert_on("the restored setting survived relaunch");
    }
}

#[test]
fn a_failure_after_a_good_answer_still_allows_an_update_to_restore() {
    let mut machine = off_by_a_failed_launch("failure after a good answer");
    machine.quit();
    machine.launch();
    machine.assert_on("the engine answered");
    machine.engine_says("off", 0, Some(PUBLISH));
    machine.trace("the engine failed later");
    assert!(!machine.setting_on());
    machine.plugin_restarts();
    assert!(!machine.setting_on(), "a restart restored a failure");
    assert!(machine.updated_while_running("updated after the failure"));
    machine.assert_on("restored after the update");
    machine.engine_says("off", 0, Some(PUBLISH));
    let before = asked(&machine).len();
    machine.update_in_settings("updated in Settings after another failure");
    machine.assert_on("restored after the update in Settings");
    assert_eq!(
        asked(&machine)[before..],
        [true, true],
        "control was saved before the engine answered"
    );
}
