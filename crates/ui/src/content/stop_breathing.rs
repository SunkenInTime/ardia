use std::time::{Duration, Instant};

use parking_lot::Mutex;

struct Clock {
    running: usize,
    since: Option<Instant>,
    breathed: Duration,
}

impl Clock {
    const IDLE: Clock = Clock {
        running: 0,
        since: None,
        breathed: Duration::ZERO,
    };

    fn began(&mut self, now: Instant) {
        if self.running == 0 {
            self.since = Some(now);
        }
        self.running += 1;
    }

    fn ended(&mut self, now: Instant) {
        if self.running == 0 {
            return;
        }
        self.running -= 1;
        if self.running == 0
            && let Some(since) = self.since.take()
        {
            self.breathed += now.saturating_duration_since(since);
        }
    }

    fn take(&mut self, now: Instant) -> Duration {
        let running = self
            .since
            .map_or(Duration::ZERO, |since| now.saturating_duration_since(since));
        let total = self.breathed + running;
        self.breathed = Duration::ZERO;
        if self.since.is_some() {
            self.since = Some(now);
        }
        total
    }
}

static CLOCK: Mutex<Clock> = Mutex::new(Clock::IDLE);

pub struct Breathing(());

impl Breathing {
    pub fn began() -> Breathing {
        CLOCK.lock().began(Instant::now());
        Breathing(())
    }
}

impl Drop for Breathing {
    fn drop(&mut self) {
        CLOCK.lock().ended(Instant::now());
    }
}

pub fn take_stop_breathing_s() -> u64 {
    CLOCK.lock().take(Instant::now()).as_secs_f64().round() as u64
}

pub fn drop_stop_breathing() {
    let _ = CLOCK.lock().take(Instant::now());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_stops_count_their_shared_time_once_and_taking_restarts_the_clock() {
        let mut clock = Clock::IDLE;
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        clock.began(at(0));
        clock.began(at(1));
        clock.ended(at(2));
        assert_eq!(clock.take(at(3)), Duration::from_secs(3));
        clock.ended(at(5));
        assert_eq!(clock.take(at(9)), Duration::from_secs(2));
        clock.ended(at(10));
        assert_eq!(clock.take(at(11)), Duration::ZERO);
    }
}
