use std::time::{Duration, Instant};

const RECOVERIES_BEFORE_RENEWAL: u32 = 2;
const SAME_STALL: Duration = Duration::from_secs(10);
const FRAMES_OF_A_WORKING_LINK: u32 = 30;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct SilentLinks {
    recoveries: u32,
    recovered_at: Option<Instant>,
    frames: u32,
}

impl SilentLinks {
    pub(super) fn link_frame(&mut self) {
        self.frames = self.frames.saturating_add(1);
    }

    pub(super) fn needs_new_layer(&mut self, now: Instant) -> bool {
        let same_stall = self.frames < FRAMES_OF_A_WORKING_LINK
            && self
                .recovered_at
                .is_some_and(|recovered_at| now <= recovered_at + SAME_STALL);
        let recoveries = if same_stall { self.recoveries } else { 0 };
        let renew = recoveries >= RECOVERIES_BEFORE_RENEWAL;
        *self = Self {
            recoveries: if renew { 0 } else { recoveries + 1 },
            recovered_at: Some(now),
            frames: 0,
        };
        renew
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn renewals(gap: Duration, frames_between: u32) -> Vec<usize> {
        let mut links = SilentLinks::default();
        let mut now = Instant::now();
        (1..=9)
            .filter(|_| {
                let renew = links.needs_new_layer(now);
                now += gap;
                (0..frames_between).for_each(|_| links.link_frame());
                renew
            })
            .collect()
    }

    #[test]
    fn every_third_recovery_of_one_stall_renews_the_layer() {
        for frames_between in [0, 6, FRAMES_OF_A_WORKING_LINK - 1] {
            for gap in [Duration::from_secs(2), SAME_STALL] {
                assert_eq!(renewals(gap, frames_between), [3, 6, 9]);
            }
        }
    }

    #[test]
    fn a_working_link_or_a_later_stall_starts_over() {
        let later = SAME_STALL + Duration::from_nanos(1);
        assert!(renewals(Duration::from_secs(2), FRAMES_OF_A_WORKING_LINK).is_empty());
        assert!(renewals(later, 0).is_empty());
    }

    #[test]
    fn no_order_of_events_renews_twice_within_three_recoveries() {
        const STEPS: u32 = 8;
        for mut code in 0..4u32.pow(STEPS) {
            let mut links = SilentLinks::default();
            let mut now = Instant::now();
            let mut quiet = 0;
            for _ in 0..STEPS {
                match code % 4 {
                    0 => {
                        let renew = links.needs_new_layer(now);
                        assert_eq!(renew, quiet == RECOVERIES_BEFORE_RENEWAL);
                        quiet = if renew { 0 } else { quiet + 1 };
                    }
                    1 => links.link_frame(),
                    2 => {
                        (0..FRAMES_OF_A_WORKING_LINK).for_each(|_| links.link_frame());
                        quiet = 0;
                    }
                    _ => {
                        now += SAME_STALL + Duration::from_nanos(1);
                        quiet = 0;
                    }
                }
                code /= 4;
            }
        }
    }
}
