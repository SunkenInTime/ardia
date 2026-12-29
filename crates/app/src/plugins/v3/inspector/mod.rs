pub mod audit;
pub mod ledger;
pub mod proc_stats;
pub mod report;

#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::sync::{Arc, Weak};
use std::time::Instant;

use gpui::App;
use ui::plugins::disclosure::AccessToggle;
use ui::plugins::inspector::{AppReport, InspectorAction, InspectorSource};

use super::manager::Manager;
use super::safe_mode::SafeModeReason;
use crate::coordinator::AppCoordinator;
use proc_stats::CpuMeter;

pub use audit::AccessAudit;
pub use ledger::ProcessLedger;

pub struct ManagerSource {
    coordinator: Weak<AppCoordinator>,
    meter: RefCell<CpuMeter>,
}

impl ManagerSource {
    pub fn new(coordinator: Weak<AppCoordinator>) -> Self {
        ManagerSource {
            coordinator,
            meter: RefCell::new(CpuMeter::default()),
        }
    }

    fn manager(&self) -> Option<Arc<Manager>> {
        self.coordinator
            .upgrade()
            .and_then(|coordinator| coordinator.plugins_v3())
    }
}

pub fn kill(manager: &Manager, plugin: &str, runtime: u64, process: u64) -> bool {
    manager
        .running(plugin)
        .filter(|ctx| ctx.runtime_token == runtime)
        .is_some_and(|ctx| ctx.processes.kill(process))
}

pub fn run(manager: &Arc<Manager>, action: InspectorAction) -> Result<(), String> {
    match action {
        InspectorAction::Reload(id) => manager.reload_timed(&id).map(|_| ()),
        InspectorAction::Disable(id) => {
            manager.set_grant(&id, AccessToggle::Enabled, false)?;
            manager.reconcile(&id)
        }
        InspectorAction::Kill {
            plugin,
            runtime,
            process,
        } => {
            if kill(manager, &plugin, runtime, process) {
                Ok(())
            } else {
                Err(format!("{plugin} has no running process {process}"))
            }
        }
        InspectorAction::EnterSafeMode => {
            manager.enter_safe_mode(SafeModeReason::Inspector);
            Ok(())
        }
        InspectorAction::ExitSafeMode => manager.exit_safe_mode().map(|_| ()),
    }
}

impl InspectorSource for ManagerSource {
    fn report(&self, _cx: &App) -> AppReport {
        match self.manager() {
            Some(manager) => report::report(&manager, &mut self.meter.borrow_mut(), Instant::now()),
            None => AppReport::default(),
        }
    }

    fn request_safe_mode(&self, on: bool, _cx: &mut App) {
        let Some(manager) = self.manager() else {
            return;
        };
        telemetry::counts::count("plugins_v3_inspector_actions");
        manager.request_safe_mode(on.then_some(SafeModeReason::Inspector));
    }

    fn act(&self, action: InspectorAction, cx: &mut App) {
        let Some(manager) = self.manager() else {
            return;
        };
        match &action {
            InspectorAction::Kill {
                plugin,
                runtime,
                process,
            } => {
                if !kill(&manager, plugin, *runtime, *process) {
                    log::info!(target: "app::plugins::v3", "{plugin} had no process {process} to kill");
                }
                return;
            }
            InspectorAction::EnterSafeMode | InspectorAction::ExitSafeMode => {
                self.request_safe_mode(action == InspectorAction::EnterSafeMode, cx);
                return;
            }
            InspectorAction::Reload(_) | InspectorAction::Disable(_) => {}
        }
        telemetry::counts::count("plugins_v3_inspector_actions");
        let spawned = crate::counted::thread_under(
            "ardia-plugins-v3-inspector",
            crate::counted::token(),
            move || {
                if let Err(problem) = run(&manager, action) {
                    log::warn!(target: "app::plugins::v3", "a Plugin Inspector action failed: {problem}");
                }
            },
        );
        if spawned.is_err() {
            log::warn!(target: "app::plugins::v3", "couldn't run a Plugin Inspector action");
        }
    }
}
