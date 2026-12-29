use std::time::{Duration, Instant};

use crate::swipe_pager::follow_critically_damped;

pub const FOLLOW_RATE: f32 = 10.0;
pub const FINISH_RATE: f32 = 30.0;
pub const TRICKLE_CEILING: f32 = 0.9;
pub const TRICKLE_RATE: f32 = 0.3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    Page { navigation: u64 },
    Measured,
}

#[derive(Clone, Copy, Debug)]
pub struct Reach {
    pace: Pace,
    at: f32,
    stepped: Instant,
}

impl Reach {
    pub fn new(now: Instant) -> Self {
        Reach {
            pace: Pace::Page { navigation: 0 },
            at: 0.0,
            stepped: now,
        }
    }

    pub fn at(&self) -> f32 {
        self.at
    }

    pub fn follow(&mut self, pace: Pace) -> bool {
        let changed = self.pace != pace;
        if changed {
            self.pace = pace;
            self.at = 0.0;
        }
        changed
    }

    pub fn start(&mut self, reported: f32, now: Instant) {
        self.at = reported.clamp(0.0, 1.0);
        self.stepped = now;
    }

    pub fn step(&mut self, reported: f32, now: Instant, still: bool) {
        let held = match self.pace {
            Pace::Measured => 0.0,
            Pace::Page { .. } if still => self.at,
            Pace::Page { .. } => trickled(self.at, now.saturating_duration_since(self.stepped)),
        };
        self.start(reported.max(held), now);
    }
}

fn trickled(reached: f32, elapsed: Duration) -> f32 {
    let room = (TRICKLE_CEILING - reached).max(0.0);
    reached + room * (1.0 - (-TRICKLE_RATE * elapsed.as_secs_f32()).exp())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Follow {
    from: f32,
    speed: f32,
    to: f32,
    rate: f32,
    start: Instant,
}

impl Follow {
    pub fn rest(value: f32, now: Instant) -> Self {
        Follow {
            from: value,
            speed: 0.0,
            to: value,
            rate: FOLLOW_RATE,
            start: now,
        }
    }

    fn state(&self, now: Instant) -> (f32, f32) {
        let elapsed = now.saturating_duration_since(self.start).as_secs_f32();
        follow_critically_damped(self.from, self.to, self.speed, elapsed, self.rate)
    }

    pub fn value(&self, now: Instant) -> f32 {
        self.state(now).0
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    pub fn aim(&mut self, to: f32, rate: f32, now: Instant) {
        let (from, speed) = self.state(now);
        *self = Follow {
            from,
            speed,
            to,
            rate,
            start: now,
        };
    }

    pub fn set(&mut self, value: f32, now: Instant) {
        *self = Follow::rest(value, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_retarget_keeps_the_place_and_never_passes_the_new_target() {
        let start = Instant::now();
        let grid = [0.0, 0.1, 0.45, 0.9, 1.0];
        let after = [0, 8, 40, 160, 600].map(Duration::from_millis);
        for from in grid {
            for first in grid {
                for second in grid {
                    for rate in [FOLLOW_RATE, FINISH_RATE] {
                        for turned in after {
                            let mut follow = Follow::rest(from, start);
                            follow.aim(first, FOLLOW_RATE, start);
                            let turn = start + turned;
                            let at = follow.value(turn);
                            follow.aim(second, rate, turn);
                            let path: Vec<f32> = (0..=200)
                                .map(|i| follow.value(turn + Duration::from_millis(8) * i))
                                .collect();
                            let case = format!("{from} -> {first} -> {second} after {turned:?}");
                            assert!((path[0] - at).abs() < 1e-6, "{case} jumped");
                            let toward = (second - at).signum();
                            assert!(
                                path.windows(2).all(|w| (w[1] - w[0]) * toward >= -1e-6),
                                "{case} turned back"
                            );
                            assert!(
                                path.iter().all(|x| (second - x) * toward >= -1e-6),
                                "{case} overshot"
                            );
                            assert!((path[200] - second).abs() < 1e-3, "{case} never arrived");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_page_creeps_and_holds_while_a_measured_pace_is_exactly_its_report() {
        let start = Instant::now();
        let later = start + Duration::from_secs(60);
        let after = |pace: Pace, first: f32, second: f32, still: bool| {
            let mut reach = Reach::new(start);
            reach.follow(pace);
            reach.start(first, start);
            reach.step(second, later, still);
            reach.at()
        };
        let page = Pace::Page { navigation: 1 };
        assert!((0.8..=TRICKLE_CEILING).contains(&after(page, 0.2, 0.2, false)));
        assert_eq!(after(page, 0.95, 0.4, false), 0.95);
        assert_eq!(after(page, 0.6, 0.4, true), 0.6);
        assert_eq!(after(Pace::Measured, 0.2, 0.2, false), 0.2);
        assert_eq!(after(Pace::Measured, 0.6, 0.1, false), 0.1);
    }
}
