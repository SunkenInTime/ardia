use std::collections::HashMap;

use state::sync_engine::IndexSet;
use state::sync_engine::clocks::through_sleep_ms;
use state::sync_engine::scope::ApplyRecords;

use super::{PasswordsAdapter, QUIET_MS};

const ROUNDS: u32 = 3;
pub(super) const REST_MS: i64 = 10 * 60_000;

pub(super) type Targets = HashMap<String, Option<String>>;

pub(super) fn targets_of(changed: &IndexSet<String>, records: &ApplyRecords) -> Targets {
    let stamp = |key: &String| records.record(key).map(|record| record.h.clone());
    changed
        .iter()
        .map(|key| (key.clone(), stamp(key)))
        .collect()
}

#[derive(Default)]
pub(super) struct Refused {
    targets: Targets,
    rounds: u32,
    pub(super) rest_until: i64,
}

impl Refused {
    fn rests(&self, targets: &Targets, now: i64) -> bool {
        now < self.rest_until
            && self.rest_until - now <= REST_MS
            && !targets.is_empty()
            && targets
                .iter()
                .all(|(key, stamp)| self.targets.get(key) == Some(stamp))
    }

    fn note(&mut self, targets: Targets, now: i64) {
        self.targets = targets;
        self.rounds = self.rounds.saturating_add(1);
        if self.rounds >= ROUNDS {
            self.rest_until = now + REST_MS;
        }
    }
}

#[derive(Default)]
pub(super) struct Writes {
    refused: usize,
    taken: usize,
}

impl Writes {
    pub(super) fn count(&mut self, taken: bool) {
        *(if taken {
            &mut self.taken
        } else {
            &mut self.refused
        }) += 1;
    }
}

impl PasswordsAdapter {
    pub(super) fn rests(&self, targets: &Targets) -> bool {
        let now = through_sleep_ms();
        !self.forced && self.with_memory(|m| m.refused.rests(targets, now))
    }

    pub(super) fn were_all_refused(&self, writes: &Writes, targets: Targets) -> bool {
        let refused = writes.refused > 0 && writes.taken == 0;
        let now = through_sleep_ms();
        self.with_memory(|m| {
            if refused {
                m.quiet_until = now + QUIET_MS;
                m.refused.note(targets, now);
            } else {
                m.refused = Refused::default();
            }
        });
        refused
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug)]
    enum Step {
        Round(&'static str, bool),
        Wait(i64),
    }

    const STEPS: [Step; 7] = [
        Step::Round("old", false),
        Step::Round("old", true),
        Step::Round("new", false),
        Step::Round("new", true),
        Step::Wait(15_000),
        Step::Wait(REST_MS),
        Step::Wait(-2 * REST_MS),
    ];

    fn targets(stamp: &str) -> Targets {
        Targets::from([("login".to_owned(), Some(stamp.to_owned()))])
    }

    #[test]
    fn every_order_of_rounds_rests_only_after_three_refusals_and_never_longer_than_the_rest() {
        const LENGTH: u32 = 6;
        let mut rested = 0;
        for order in 0..STEPS.len().pow(LENGTH) {
            let mut left = order;
            let mut now = 1_000 * REST_MS;
            let mut refused = Refused::default();
            let mut in_a_row = 0;
            let mut last = None;
            for _ in 0..LENGTH {
                let step = STEPS[left % STEPS.len()];
                left /= STEPS.len();
                let (stamp, taken) = match step {
                    Step::Wait(ms) => {
                        now += ms;
                        continue;
                    }
                    Step::Round(stamp, taken) => (stamp, taken),
                };
                let expected = in_a_row >= ROUNDS
                    && last.is_some_and(|(tried, at)| {
                        tried == stamp && (at..at + REST_MS).contains(&now)
                    });
                assert_eq!(
                    refused.rests(&targets(stamp), now),
                    expected,
                    "order {order}"
                );
                if expected {
                    rested += 1;
                } else if taken {
                    refused = Refused::default();
                    (in_a_row, last) = (0, None);
                } else {
                    refused.note(targets(stamp), now);
                    in_a_row += 1;
                    last = Some((stamp, now));
                }
            }
        }
        assert!(rested > 0);
    }

    #[test]
    fn only_changes_that_were_all_refused_rest() {
        let both = Targets::from([("a".to_owned(), None), ("b".to_owned(), None)]);
        let one = Targets::from([("a".to_owned(), None)]);
        let mut refused = Refused::default();
        for _ in 0..ROUNDS {
            refused.note(one.clone(), 0);
        }
        assert!(refused.rests(&one, 1));
        assert!(!refused.rests(&both, 1));
        assert!(!refused.rests(&Targets::new(), 1));
        refused.note(both, 0);
        assert!(refused.rests(&one, 1));
    }
}
