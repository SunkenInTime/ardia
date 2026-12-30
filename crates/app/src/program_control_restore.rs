use std::path::Path;
use std::sync::Arc;

use engine::{BrowserEngine, EngineError};
use serde_json::{Value, json};
use telemetry::Consent;

use super::{
    CONTROL_KEY, ControlFailure, ControlStopKind, ControlWrites, ProgramControlBook, Queued,
};
use crate::coordinator::AppCoordinator;

const ENGINE_FOLDERS: [&str; 2] = ["Chromium", "User Data"];
const MAX_ENGINE_STATE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Default)]
pub(super) struct Restore {
    wanted: bool,
    off_since_launch: bool,
    asked_this_run: bool,
    asked_after: Option<u64>,
}

impl Restore {
    pub(super) fn committed(&mut self, on: bool, first: bool) {
        self.wanted = false;
        self.off_since_launch |= !on && !first;
        self.asked_this_run &= !on;
    }
}

impl ControlWrites {
    fn ask_to_stop_unless_on(&mut self, consent: Option<Consent>) {
        if self.applied_on == Some(true) {
            return;
        }
        self.latest_request += 1;
        self.queue.push_back(Queued {
            request: self.latest_request,
            on: false,
            first: false,
            consent,
        });
    }
}

impl ProgramControlBook {
    fn want_restore(&mut self, updated: bool) -> bool {
        let restore = &mut self.writes.lock().restore;
        if restore.wanted {
            return false;
        }
        restore.wanted = !restore.asked_this_run
            && restore.asked_after.is_none()
            && (updated || !restore.off_since_launch);
        restore.wanted
    }

    fn take_restore(&mut self) -> bool {
        std::mem::take(&mut self.writes.lock().restore.wanted)
    }

    fn restore_asked(&mut self) {
        let statuses = self.statuses_applied();
        let restore = &mut self.writes.lock().restore;
        restore.wanted = false;
        restore.asked_this_run = true;
        restore.asked_after = Some(statuses);
    }

    fn restore_ended(&mut self) -> Option<u64> {
        self.writes.lock().restore.asked_after.take()
    }

    fn server_taken_since(&self, asked_after: u64) -> bool {
        self.statuses_applied() > asked_after
            && matches!(
                self.failure(),
                Some(ControlFailure::Policy | ControlFailure::Stopped)
            )
    }
}

pub(crate) fn remote_debugging_on(data_dir: &Path) -> bool {
    ENGINE_FOLDERS.iter().any(|folder| {
        let path = data_dir.join(folder).join(crate::cli::ENGINE_STATE_FILE);
        crate::plugins::folders::read_regular_capped(&path, MAX_ENGINE_STATE_BYTES)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .is_some_and(|state| state["devtools"]["remote_debugging"]["user-enabled"] == true)
    })
}

fn refused_or_taken(status: &Value) -> bool {
    status
        .get("reason")
        .and_then(Value::as_str)
        .is_some_and(|reason| {
            matches!(
                ControlStopKind::of(reason),
                ControlStopKind::Policy | ControlStopKind::Stopped
            )
        })
}

impl AppCoordinator {
    pub(crate) fn restore_migrated_control(&self) -> Result<(), String> {
        self.restore_control(None)
    }

    pub(super) fn restore_control(&self, request: Option<u64>) -> Result<(), String> {
        if !self.program_control_on() {
            let writes = self.bridge.lock().program_control.writes();
            self.store()
                .dispatch_if(
                    state::Action::InferSettings {
                        patch: state::settings::SettingsPatch::new().set(CONTROL_KEY, true),
                    },
                    |state| {
                        !state.settings.cli_control
                            && !state.settings_meta.chosen_here(CONTROL_KEY)
                            && request.is_none_or(|id| writes.lock().latest_request == id)
                    },
                )
                .map_err(|problem| problem.to_string())?;
        }
        if self.program_control_on() {
            self.sync_control_server();
        } else {
            log::info!("Command Line: control is off. Turn on Command Line in Settings › Plugins.");
        }
        Ok(())
    }

    pub(crate) fn restore_control_after_failure(&self, updated: bool) {
        let wanted = self.bridge.lock().program_control.want_restore(updated);
        if wanted {
            self.sync_control_server();
        }
    }

    pub(super) fn ask_before_restoring(&self, engine: &Arc<dyn BrowserEngine>) {
        if !self.bridge.lock().program_control.take_restore() {
            return;
        }
        let state = self.store().snapshot();
        if state.settings.cli_control || state.settings_meta.chosen_here(CONTROL_KEY) {
            return;
        }
        self.bridge.lock().program_control.restore_asked();
        let call = engine.call_service("ac_cli_control", "", &json!({ "on": true }).to_string());
        let weak = self.weak();
        self.spawn(async move {
            let answer = call.await;
            let Some(coordinator) = weak.upgrade() else {
                return;
            };
            match answer {
                Ok(status) if refused_or_taken(&status) => {
                    coordinator.bridge.lock().program_control.restore_ended();
                    log::info!("control: stays off, the engine refused it or gave its server away");
                }
                Ok(_) => coordinator.check_again_before_restoring(),
                Err(EngineError::Cancelled) => {
                    coordinator.bridge.lock().program_control.restore_ended();
                }
                Err(problem) => {
                    log::warn!("control: stays off, the engine gave no answer: {problem}");
                    coordinator.finish_control_restore(false);
                }
            }
        });
    }

    fn check_again_before_restoring(&self) {
        let checking = self
            .plugins_v3()
            .is_some_and(|manager| manager.finish_control_restore_in_background());
        if !checking {
            self.finish_control_restore(false);
        }
    }

    pub(crate) fn finish_control_restore(&self, approved: bool) {
        let undisturbed = {
            let mut bridge = self.bridge.lock();
            let book = &mut bridge.program_control;
            let Some(asked_after) = book.restore_ended() else {
                return;
            };
            !book.server_taken_since(asked_after)
        };
        if !approved || !undisturbed {
            log::info!("Command Line: control wasn't restored after asking the engine");
        } else if let Err(problem) = self.restore_migrated_control() {
            log::warn!("Command Line: couldn't restore control: {problem}");
        }
        let consent = telemetry::counts::consent_in_scope();
        let writes = self.bridge.lock().program_control.writes();
        writes.lock().ask_to_stop_unless_on(consent);
        self.sync_control_server();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_queued_update_survives_every_order_of_restarts_until_control_changes() {
        for updates in 0u8..32 {
            for changed in [false, true] {
                let mut book = ProgramControlBook::default();
                assert!(book.want(true, None));
                assert!(book.want(false, None));
                for step in 0..5 {
                    book.want_restore(updates & (1 << step) != 0);
                }
                if changed {
                    assert!(book.want(true, None));
                    assert!(book.want(false, None));
                }
                assert_eq!(
                    book.take_restore(),
                    updates != 0 && !changed,
                    "updates={updates:05b}, changed={changed}"
                );
                assert!(!book.take_restore());
            }
        }
    }

    fn asked_with_a_late_wish_then_taken() -> ProgramControlBook {
        let mut book = ProgramControlBook::default();
        assert!(book.want_restore(false));
        assert!(book.take_restore());
        assert!(book.want_restore(true));
        book.restore_asked();
        book.server_changed(&json!({
            "state": "off",
            "connections": 0,
            "generation": 1,
            "reason": "The control server stopped.",
        }));
        book
    }

    #[test]
    fn a_wish_between_taking_and_asking_never_moves_the_first_baseline() {
        let mut book = asked_with_a_late_wish_then_taken();
        assert!(!book.take_restore(), "the engine would be asked twice");
        assert_eq!(book.restore_ended(), Some(0));
        assert!(book.server_taken_since(0), "the lost server was hidden");
        let mut ended_first = asked_with_a_late_wish_then_taken();
        assert_eq!(ended_first.restore_ended(), Some(0));
        assert!(
            !ended_first.take_restore(),
            "the engine would be asked again after it lost its server"
        );
    }

    #[test]
    fn a_wish_while_the_engine_is_asked_never_outlives_the_request() {
        let mut book = ProgramControlBook::default();
        assert!(book.want_restore(false));
        assert!(book.take_restore());
        book.restore_asked();
        assert!(!book.want_restore(true));
        assert_eq!(book.restore_ended(), Some(0));
        assert!(!book.take_restore());
    }

    #[test]
    fn a_person_turning_it_on_while_the_engine_is_asked_allows_no_second_request() {
        let mut book = ProgramControlBook::default();
        assert!(book.want(false, None));
        assert!(book.want_restore(false));
        assert!(book.take_restore());
        book.restore_asked();
        assert!(book.want(true, None));
        assert!(book.want(false, None));
        assert!(!book.want_restore(true), "two requests at once");
        assert_eq!(book.restore_ended(), Some(0));
        assert!(book.want_restore(true));
    }
}
