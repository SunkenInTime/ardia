#[cfg_attr(windows, path = "awake/platform/windows.rs")]
#[cfg_attr(not(windows), path = "awake/platform/steady.rs")]
mod platform;
#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use parking_lot::Mutex;

use super::STALL_FLOOR_US;
use crate::record::now_ns;

pub(super) const CLOCK_NOISE_NS: u64 = 50_000_000;
const LOGGED_SLEEPS: usize = 8;
static SLEPT_BEFORE_TURN_NS: AtomicU64 = AtomicU64::new(u64::MAX);
const NEVER_LOGGED: u64 = u64::MAX;
static SLEPT_WHEN_LOGGED_NS: AtomicU64 = AtomicU64::new(NEVER_LOGGED);
static SLEEPS: Mutex<SleepLog> = Mutex::new(SleepLog::EMPTY);
#[cfg(test)]
static TEST_SLEPT_NS: AtomicU64 = AtomicU64::new(0);
#[cfg(test)]
static TEST_LOOKUPS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy)]
struct Sleep {
    noticed_at_ns: u64,
    slept_ns: u64,
}

struct SleepLog {
    recent: [Sleep; LOGGED_SLEEPS],
    next: usize,
}

impl SleepLog {
    const EMPTY: Self = Self {
        recent: [Sleep {
            noticed_at_ns: 0,
            slept_ns: 0,
        }; LOGGED_SLEEPS],
        next: 0,
    };

    fn log(&mut self, slept_ns: u64, noticed_at_ns: u64) {
        if !is_news(slept_ns) {
            return;
        }
        let logged_ns = SLEPT_WHEN_LOGGED_NS.swap(slept_ns, Relaxed);
        if logged_ns != NEVER_LOGGED {
            self.recent[self.next] = Sleep {
                noticed_at_ns,
                slept_ns: slept_ns - logged_ns,
            };
            self.next = (self.next + 1) % LOGGED_SLEEPS;
        }
    }

    fn slept_between_ns(&self, start_ns: u64, end_ns: u64) -> u64 {
        self.recent
            .iter()
            .filter(|sleep| sleep.noticed_at_ns > start_ns)
            .filter(|sleep| sleep.noticed_at_ns.saturating_sub(sleep.slept_ns) < end_ns)
            .map(|sleep| slept_inside_ns(sleep.noticed_at_ns - start_ns, sleep.slept_ns))
            .fold(0, u64::saturating_add)
            .min(end_ns.saturating_sub(start_ns))
    }
}

fn slept_ns() -> u64 {
    #[cfg(not(test))]
    {
        platform::slept_ns()
    }
    #[cfg(test)]
    {
        TEST_SLEPT_NS.load(Relaxed)
    }
}

pub(crate) fn notice_sleep() -> u64 {
    let slept_ns = slept_ns();
    if is_news(slept_ns) {
        let noticed_at_ns = now_ns();
        if let Some(mut sleeps) = SLEEPS.try_lock() {
            sleeps.log(slept_ns, noticed_at_ns);
        }
    }
    slept_ns
}

pub(super) fn turn_began() {
    SLEPT_BEFORE_TURN_NS.store(notice_sleep(), Relaxed);
}

fn is_news(slept_ns: u64) -> bool {
    let logged_ns = SLEPT_WHEN_LOGGED_NS.load(Relaxed);
    logged_ns == NEVER_LOGGED || slept_ns.saturating_sub(logged_ns) >= CLOCK_NOISE_NS
}

pub(crate) fn slept_between_ns(start_ns: u64, end_ns: u64) -> u64 {
    if end_ns.saturating_sub(start_ns) < STALL_FLOOR_US * 1_000 {
        return 0;
    }
    #[cfg(test)]
    TEST_LOOKUPS.fetch_add(1, Relaxed);
    let (slept_ns, noticed_at_ns) = (slept_ns(), now_ns());
    let mut sleeps = SLEEPS.lock();
    sleeps.log(slept_ns, noticed_at_ns);
    sleeps.slept_between_ns(start_ns, end_ns)
}

pub(crate) fn awake_between_ns(start_ns: u64, end_ns: u64) -> u64 {
    end_ns
        .saturating_sub(start_ns)
        .saturating_sub(slept_between_ns(start_ns, end_ns))
}

pub(crate) fn slept_since_ns(before_ns: u64) -> u64 {
    let slept = slept_ns().saturating_sub(before_ns);
    if slept < CLOCK_NOISE_NS { 0 } else { slept }
}

pub(super) fn slept_this_turn_ns() -> u64 {
    slept_since_ns(SLEPT_BEFORE_TURN_NS.load(Relaxed))
}

pub(crate) fn turn_now_ns() -> u64 {
    now_ns().saturating_sub(slept_this_turn_ns())
}

const fn slept_inside_ns(length_ns: u64, slept_ns: u64) -> u64 {
    if slept_ns > length_ns.saturating_add(CLOCK_NOISE_NS) {
        0
    } else if slept_ns > length_ns {
        length_ns
    } else {
        slept_ns
    }
}

#[cfg(any(test, kani))]
fn check_sleep_inside(awake_ns: u64, slept_ns: u64, noise_ns: u64) {
    let length_ns = awake_ns.saturating_add(slept_ns);
    let measured_ns = slept_ns.saturating_add(noise_ns);
    let inside = slept_inside_ns(length_ns, measured_ns);
    assert!(inside <= length_ns);
    if noise_ns <= CLOCK_NOISE_NS && length_ns < u64::MAX {
        assert!(length_ns - inside <= awake_ns);
        assert!(length_ns - inside >= awake_ns.saturating_sub(noise_ns));
    }
}

#[cfg(kani)]
#[kani::proof]
fn a_sleep_inside_a_stretch_never_adds_to_it() {
    check_sleep_inside(kani::any(), kani::any(), kani::any());
}

#[cfg(test)]
pub(crate) fn slept_for_tests(ns: u64) {
    TEST_SLEPT_NS.fetch_add(ns, Relaxed);
}

#[cfg(test)]
pub(super) fn reset_for_tests() {
    TEST_SLEPT_NS.store(0, Relaxed);
    TEST_LOOKUPS.store(0, Relaxed);
    SLEPT_BEFORE_TURN_NS.store(u64::MAX, Relaxed);
    SLEPT_WHEN_LOGGED_NS.store(NEVER_LOGGED, Relaxed);
    *SLEEPS.lock() = SleepLog::EMPTY;
}
