use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Poll, Waker};
use std::time::{Duration, Instant};

use futures::channel::oneshot;
use parking_lot::{Mutex, RwLock};

type Reading = Arc<dyn Fn() -> Instant + Send + Sync>;

#[derive(Default)]
struct Shared {
    reading: RwLock<Option<Reading>>,
    sleepers: Mutex<Vec<Waker>>,
}

#[derive(Clone, Default)]
pub struct Clock(Arc<Shared>);

impl Clock {
    pub fn now(&self) -> Instant {
        match self.0.reading.read().as_ref() {
            Some(reading) => reading(),
            None => Instant::now(),
        }
    }

    pub fn set(&self, reading: impl Fn() -> Instant + Send + Sync + 'static) {
        *self.0.reading.write() = Some(Arc::new(reading));
        self.moved();
    }

    pub fn moved(&self) {
        let sleepers = std::mem::take(&mut *self.0.sleepers.lock());
        for sleeper in sleepers {
            sleeper.wake();
        }
    }

    fn injected(&self) -> bool {
        self.0.reading.read().is_some()
    }

    pub(crate) fn sleep(
        &self,
        name: &'static str,
        delay: Duration,
    ) -> impl Future<Output = Result<(), oneshot::Canceled>> + 'static {
        self.sleep_until(name, self.now() + delay)
    }

    pub(crate) fn sleep_until(
        &self,
        name: &'static str,
        due: Instant,
    ) -> impl Future<Output = Result<(), oneshot::Canceled>> + 'static {
        let clock = self.clone();
        let mut timer: Option<oneshot::Receiver<()>> = None;
        std::future::poll_fn(move |cx| {
            loop {
                let left = due.saturating_duration_since(clock.now());
                if left.is_zero() {
                    return Poll::Ready(Ok(()));
                }
                if clock.injected() {
                    let mut sleepers = clock.0.sleepers.lock();
                    if !sleepers.iter().any(|w| w.will_wake(cx.waker())) {
                        sleepers.push(cx.waker().clone());
                    }
                }
                let armed = timer.get_or_insert_with(|| crate::counted::sleep_under(name, left));
                match Pin::new(armed).poll(cx) {
                    Poll::Pending => return Poll::Pending,
                    Poll::Ready(Err(canceled)) => return Poll::Ready(Err(canceled)),
                    Poll::Ready(Ok(())) => timer = None,
                }
            }
        })
    }
}

impl std::fmt::Debug for Clock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Clock")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::task::Context;

    const BEYOND_ANY_STALL: Duration = Duration::from_secs(24 * 60 * 60);

    #[test]
    fn a_set_clock_is_read_by_every_copy() {
        let clock = Clock::default();
        let copy = clock.clone();
        let fixed = Instant::now() + Duration::from_secs(60);
        clock.set(move || fixed);
        assert_eq!(copy.now(), fixed);
    }

    fn held_clock() -> (Clock, Arc<AtomicU64>) {
        let clock = Clock::default();
        let start = Instant::now();
        let passed = Arc::new(AtomicU64::new(0));
        let reading = passed.clone();
        clock.set(move || start + Duration::from_millis(reading.load(Ordering::Relaxed)));
        (clock, passed)
    }

    #[test]
    fn a_sleep_on_a_held_clock_ends_only_when_the_clock_passes_it() {
        let (clock, passed) = held_clock();
        let woken = Arc::new(AtomicU64::new(0));
        let waker = Waker::from(Arc::new(CountWakes(woken.clone())));
        let mut cx = Context::from_waker(&waker);
        let due = BEYOND_ANY_STALL.as_millis() as u64;
        let mut sleep = Box::pin(clock.sleep("clock-test", BEYOND_ANY_STALL));
        assert!(sleep.as_mut().poll(&mut cx).is_pending());
        assert_eq!(clock.0.sleepers.lock().len(), 1);
        passed.store(due - 1, Ordering::Relaxed);
        clock.moved();
        assert!(clock.0.sleepers.lock().is_empty());
        assert_eq!(woken.load(Ordering::Relaxed), 1);
        assert!(sleep.as_mut().poll(&mut cx).is_pending());
        assert_eq!(clock.0.sleepers.lock().len(), 1);
        passed.store(due, Ordering::Relaxed);
        clock.moved();
        assert_eq!(woken.load(Ordering::Relaxed), 2);
        assert!(matches!(sleep.as_mut().poll(&mut cx), Poll::Ready(Ok(()))));
    }

    #[test]
    fn a_sleep_on_the_real_clock_parks_no_waker_in_the_clock() {
        let clock = Clock::default();
        let waker = Waker::from(Arc::new(CountWakes(Arc::default())));
        let mut cx = Context::from_waker(&waker);
        let mut sleep = Box::pin(clock.sleep("clock-test", BEYOND_ANY_STALL));
        assert!(sleep.as_mut().poll(&mut cx).is_pending());
        assert!(sleep.as_mut().poll(&mut cx).is_pending());
        assert!(clock.0.sleepers.lock().is_empty());
    }

    struct CountWakes(Arc<AtomicU64>);

    impl std::task::Wake for CountWakes {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
}
