use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use super::{Client, Consent, LocalReading};

type Hook = Arc<dyn Fn() + Send + Sync>;
type ReadingHook = Arc<dyn Fn(LocalReading, u64, Option<Consent>) + Send + Sync>;

#[derive(Clone)]
pub(super) enum TimerHook {
    Plain(Hook),
    WithLocalReading(ReadingHook),
    Rescheduling(Arc<dyn Fn() -> Option<Duration> + Send + Sync>),
}

pub(super) struct Timer {
    pub(super) due: Instant,
    pub(super) every: Option<Duration>,
    pub(super) hook: TimerHook,
}

#[derive(Default)]
struct Pending {
    closed: bool,
    timers: Vec<Timer>,
    schedules: Vec<Duration>,
}

#[derive(Default)]
pub(super) struct Added(Mutex<Pending>);

impl Added {
    pub(super) fn push_timer(
        &self,
        first: Duration,
        every: Option<Duration>,
        hook: TimerHook,
    ) -> bool {
        let mut pending = self.0.lock();
        if pending.closed {
            return false;
        }
        pending.timers.push(Timer {
            due: Instant::now() + first,
            every,
            hook,
        });
        true
    }

    pub(super) fn push_schedule(&self, delay: Duration) -> bool {
        let mut pending = self.0.lock();
        if pending.closed {
            return false;
        }
        pending.schedules.push(delay);
        true
    }

    pub(super) fn close(&self) {
        self.0.lock().closed = true;
    }

    pub(super) fn take(&self) -> (Vec<Timer>, Vec<Duration>) {
        let mut pending = self.0.lock();
        (
            std::mem::take(&mut pending.timers),
            std::mem::take(&mut pending.schedules),
        )
    }
}

impl Client {
    pub fn every(
        &self,
        first: Duration,
        every: Option<Duration>,
        hook: impl Fn() + Send + Sync + 'static,
    ) {
        self.add_timer(first, every, TimerHook::Plain(Arc::new(hook)));
    }

    pub fn rescheduling(
        &self,
        first: Duration,
        hook: impl Fn() -> Option<Duration> + Send + Sync + 'static,
    ) {
        self.add_timer(first, None, TimerHook::Rescheduling(Arc::new(hook)));
    }

    pub fn every_with_local_reading(
        &self,
        first: Duration,
        every: Option<Duration>,
        hook: impl Fn(LocalReading, u64, Option<Consent>) + Send + Sync + 'static,
    ) {
        self.add_timer(first, every, TimerHook::WithLocalReading(Arc::new(hook)));
    }
}
