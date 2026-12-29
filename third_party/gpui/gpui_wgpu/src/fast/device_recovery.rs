use std::{
    cell::Cell,
    time::{Duration, Instant},
};

const SETTLE: Duration = Duration::from_millis(350);
const LONGEST_WAIT: Duration = Duration::from_secs(1);
const FAILURES_BEFORE_SOFTWARE: u32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceRecovery {
    Recovered,
    RetryIn(Duration),
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RecoveryPace {
    next_try: Option<Instant>,
    failures: u32,
    lost_software: bool,
}

thread_local! {
    static PACE: Cell<RecoveryPace> = Cell::new(RecoveryPace::default());
}

pub(crate) fn with_pace<R>(change: impl FnOnce(&mut RecoveryPace) -> R) -> R {
    let mut pace = PACE.get();
    let result = change(&mut pace);
    PACE.set(pace);
    result
}

impl RecoveryPace {
    pub(crate) fn lost(&mut self, software: bool, now: Instant) {
        *self = Self {
            next_try: Some(now + SETTLE),
            failures: 0,
            lost_software: software,
        };
    }

    pub(crate) fn wait(&mut self, now: Instant) -> Option<Duration> {
        let next_try = *self.next_try.get_or_insert(now + SETTLE);
        (now < next_try).then(|| next_try - now)
    }

    pub(crate) fn rejects_software(&self) -> bool {
        !self.lost_software && self.failures < FAILURES_BEFORE_SOFTWARE
    }

    pub(crate) fn failed(&mut self, now: Instant) -> Duration {
        self.failures = self.failures.saturating_add(1);
        let wait = SETTLE
            .saturating_mul(1 << self.failures.min(8))
            .min(LONGEST_WAIT);
        self.next_try = Some(now + wait);
        wait
    }

    pub(crate) fn recovered(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn tries_wait_for_the_driver_and_then_longer_after_each_failure() {
        let mut now = Instant::now();
        let mut pace = RecoveryPace::default();
        pace.lost(false, now);
        let mut waits = Vec::new();
        for _ in 0..7 {
            let wait = pace.wait(now).expect("a try isn't due at once");
            waits.push(wait.as_millis());
            assert_eq!(pace.wait(now + wait - MS), Some(MS));
            now += wait;
            assert_eq!(pace.wait(now), None, "the try is due");
            assert_eq!(pace.failed(now), pace.wait(now).unwrap());
        }
        assert_eq!(waits, [350, 700, 1_000, 1_000, 1_000, 1_000, 1_000]);
    }

    #[test]
    fn software_is_taken_back_at_once_or_after_a_card_stays_away() {
        let now = Instant::now();
        let mut pace = RecoveryPace::default();
        pace.lost(true, now);
        assert!(!pace.rejects_software(), "the lost device was software");
        pace.lost(false, now);
        for failure in 0..FAILURES_BEFORE_SOFTWARE {
            assert!(pace.rejects_software(), "after {failure} failures");
            pace.failed(now);
        }
        assert!(!pace.rejects_software(), "a slow window beats a frozen one");
    }

    #[test]
    fn a_recovery_starts_the_next_loss_over() {
        let now = Instant::now();
        let mut pace = RecoveryPace::default();
        pace.lost(true, now);
        for _ in 0..20 {
            pace.failed(now);
        }
        pace.recovered();
        pace.lost(false, now);
        assert_eq!(pace.wait(now), Some(SETTLE));
        assert!(pace.rejects_software());
    }

    #[test]
    fn no_order_of_windows_drawing_tries_early_or_waits_past_the_limit() {
        const STEPS: [u64; 4] = [0, 16, 350, 1_000];
        for sequence in 0..STEPS.len().pow(8) {
            let mut now = Instant::now();
            let mut pace = RecoveryPace::default();
            pace.lost(false, now);
            let mut due = now + SETTLE;
            let mut rest = sequence;
            for _ in 0..8 {
                now += Duration::from_millis(STEPS[rest % STEPS.len()]);
                rest /= STEPS.len();
                match pace.wait(now) {
                    Some(wait) => assert_eq!(now + wait, due, "{sequence}"),
                    None => {
                        assert!(now >= due, "{sequence}");
                        let wait = pace.failed(now);
                        assert!(wait > SETTLE && wait <= LONGEST_WAIT, "{sequence}");
                        due = now + wait;
                    }
                }
            }
        }
    }
}
