use super::*;

const LONGEST_READ: f64 = 3600.0;

fn time_left(until: f64, now: f64) -> Duration {
    Duration::from_secs_f64((until - now).clamp(0.0, LONGEST_READ))
}

impl AppCoordinator {
    pub(crate) fn end_control_asks(&self) {
        let gate = self.control_gate();
        let ended = gate.state.lock().doorbell.stop();
        self.deliver(&gate, ended);
    }

    pub(crate) fn control_may_run(&self, connection: u64) -> bool {
        self.control_connection_matches(connection, |grant, retired| {
            !retired && grant.until.is_none_or(|until| until > now_seconds())
        })
    }

    pub(crate) fn control_time_left(&self, connection: u64) -> Option<Duration> {
        let mut until = None;
        self.control_connection_matches(connection, |grant, _| {
            until = grant.until;
            true
        });
        Some(time_left(until?, now_seconds()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pipe_waits_until_the_approval_ends_and_looks_again_every_hour() {
        for (until, wait) in [
            (0.0, 0.0),
            (99.0, 0.0),
            (100.0, 0.0),
            (100.5, 0.5),
            (1_900.0, 1_800.0),
            (9_000_000.0, LONGEST_READ),
            (f64::INFINITY, LONGEST_READ),
        ] {
            assert_eq!(time_left(until, 100.0), Duration::from_secs_f64(wait));
        }
    }
}
