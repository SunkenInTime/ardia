use ardia_telemetry::engine_process::{EngineProcessEvent, note_engine_process};

use crate::supervisor::{KillReason, SupervisorState};

pub(crate) fn count_loss(reason: KillReason, spawned: bool, next: SupervisorState) {
    for event in loss_events(reason, spawned, next).into_iter().flatten() {
        note_engine_process(event);
    }
}

fn loss_events(
    reason: KillReason,
    spawned: bool,
    next: SupervisorState,
) -> [Option<EngineProcessEvent>; 2] {
    let loss = match reason {
        KillReason::Exited if spawned => EngineProcessEvent::Crashed,
        KillReason::Exited => EngineProcessEvent::SpawnFailed,
        KillReason::Hung => EngineProcessEvent::Hung,
        KillReason::StartupTimeout => EngineProcessEvent::StartupTimedOut,
        KillReason::Shutdown | KillReason::ShutdownTimeout => return [None, None],
    };
    let outcome = match next {
        SupervisorState::Restarting { .. } => Some(EngineProcessEvent::Restarting),
        SupervisorState::Failed => Some(EngineProcessEvent::GaveUp),
        SupervisorState::Idle
        | SupervisorState::Starting { .. }
        | SupervisorState::Running { .. }
        | SupervisorState::Stopping { .. }
        | SupervisorState::Stopped => None,
    };
    [Some(loss), outcome]
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;
    use crate::supervisor::{Supervisor, SupervisorAction, SupervisorConfig, SupervisorInput};

    const STEP_MS: u64 = 5;
    const STEPS: u32 = 8;
    const MAX_RESTARTS: u32 = 1;

    fn config() -> SupervisorConfig {
        SupervisorConfig {
            heartbeat_interval_ms: 1,
            hang_timeout_ms: STEP_MS,
            startup_timeout_ms: STEP_MS,
            shutdown_grace_ms: STEP_MS,
            backoff_base_ms: 1,
            backoff_max_ms: 1,
            stable_after_ms: 1_000,
            max_consecutive_restarts: MAX_RESTARTS,
        }
    }

    #[test]
    fn every_sequence_counts_each_loss_once_with_exactly_one_outcome() {
        let mut seen = BTreeSet::new();
        for sequence in 0..4u32.pow(STEPS) {
            let mut supervisor = Supervisor::new(config());
            supervisor.step(0, SupervisorInput::Start);
            let mut counted: BTreeMap<&str, u64> = BTreeMap::new();
            let mut now = 0;
            for step in 0..STEPS {
                let epoch = supervisor.epoch();
                let input = match sequence / 4u32.pow(step) % 4 {
                    0 => SupervisorInput::Alive { epoch },
                    1 => SupervisorInput::Exited { epoch },
                    2 => {
                        now += STEP_MS;
                        SupervisorInput::Tick
                    }
                    _ => SupervisorInput::Shutdown,
                };
                if let SupervisorAction::Kill { reason, .. } = supervisor.step(now, input) {
                    for event in loss_events(reason, true, supervisor.state())
                        .into_iter()
                        .flatten()
                    {
                        *counted.entry(event.field()).or_default() += 1;
                    }
                }
            }
            let of = |event: EngineProcessEvent| counted.get(event.field()).copied().unwrap_or(0);
            let losses = of(EngineProcessEvent::Crashed)
                + of(EngineProcessEvent::Hung)
                + of(EngineProcessEvent::StartupTimedOut);
            assert_eq!(losses, supervisor.total_restarts());
            assert_eq!(
                losses,
                of(EngineProcessEvent::Restarting) + of(EngineProcessEvent::GaveUp)
            );
            assert_eq!(
                of(EngineProcessEvent::GaveUp) == 1,
                supervisor.state() == SupervisorState::Failed
            );
            seen.extend(counted.into_keys());
        }
        assert_eq!(seen.len(), 5, "a kind of loss was never reached: {seen:?}");
    }

    #[test]
    fn an_engine_that_never_spawned_is_not_counted_as_a_crash() {
        let next = SupervisorState::Restarting { until_ms: 1 };
        assert_eq!(
            loss_events(KillReason::Exited, false, next),
            [
                Some(EngineProcessEvent::SpawnFailed),
                Some(EngineProcessEvent::Restarting)
            ]
        );
    }

    #[test]
    fn a_requested_shutdown_counts_nothing() {
        for reason in [KillReason::Shutdown, KillReason::ShutdownTimeout] {
            assert_eq!(
                loss_events(reason, true, SupervisorState::Stopped),
                [None, None]
            );
        }
    }
}
