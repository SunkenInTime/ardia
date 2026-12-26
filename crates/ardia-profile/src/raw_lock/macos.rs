use std::cell::UnsafeCell;
use std::time::{Duration, Instant};

use parking_lot::lock_api::{GuardNoSend, RawMutex, RawMutexTimed};

const TRY_AGAIN_AFTER: Duration = Duration::from_millis(1);

pub struct RawLock(UnsafeCell<libc::os_unfair_lock>);

unsafe impl Send for RawLock {}
unsafe impl Sync for RawLock {}

unsafe impl RawMutex for RawLock {
    const INIT: Self = RawLock(UnsafeCell::new(libc::OS_UNFAIR_LOCK_INIT));

    type GuardMarker = GuardNoSend;

    #[inline]
    fn lock(&self) {
        unsafe { libc::os_unfair_lock_lock(self.0.get()) }
    }

    #[inline]
    fn try_lock(&self) -> bool {
        unsafe { libc::os_unfair_lock_trylock(self.0.get()) }
    }

    #[inline]
    unsafe fn unlock(&self) {
        unsafe { libc::os_unfair_lock_unlock(self.0.get()) }
    }
}

unsafe impl RawMutexTimed for RawLock {
    type Duration = Duration;
    type Instant = Instant;

    fn try_lock_for(&self, wait: Duration) -> bool {
        match Instant::now().checked_add(wait) {
            Some(until) => self.try_lock_until(until),
            None => {
                self.lock();
                true
            }
        }
    }

    fn try_lock_until(&self, until: Instant) -> bool {
        loop {
            if self.try_lock() {
                return true;
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            std::thread::sleep(left.min(TRY_AGAIN_AFTER));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};

    use ardia_platform::scheduling::ThreadRole;

    use crate::strict::Mutex;

    fn base_priority() -> i32 {
        unsafe {
            let mut info: libc::thread_extended_info_data_t = std::mem::zeroed();
            let mut count = libc::THREAD_EXTENDED_INFO_COUNT;
            let result = libc::thread_info(
                libc::pthread_mach_thread_np(libc::pthread_self()),
                libc::THREAD_EXTENDED_INFO as libc::thread_flavor_t,
                (&raw mut info).cast(),
                &mut count,
            );
            assert_eq!(result, 0);
            info.pth_priority
        }
    }

    #[test]
    fn a_low_priority_holder_gets_the_priority_of_the_thread_that_waits() {
        let shared = Arc::new(Mutex::new(()));
        let held = Arc::clone(&shared);
        let (tell, taken) = mpsc::channel();
        let holder = std::thread::spawn(move || {
            ThreadRole::Utility.apply();
            let guard = held.lock();
            let alone = base_priority();
            tell.send(()).unwrap();
            let gives_up = Instant::now() + Duration::from_secs(20);
            while base_priority() <= alone && Instant::now() < gives_up {
                std::thread::sleep(Duration::from_millis(1));
            }
            let wanted = base_priority();
            drop(guard);
            (alone, wanted)
        });
        taken.recv().unwrap();
        std::thread::spawn(move || {
            ThreadRole::Interactive.apply();
            drop(shared.lock());
        })
        .join()
        .unwrap();
        let (alone, wanted) = holder.join().unwrap();
        assert!(
            wanted > alone,
            "the holder stayed at {alone} while a more urgent thread waited"
        );
    }

    #[test]
    fn a_limited_wait_gives_up_on_a_held_lock_and_takes_a_free_one() {
        let shared = Mutex::new(1);
        let held = shared.lock();
        assert!(shared.try_lock().is_none(), "asked by the holder itself");
        std::thread::scope(|scope| {
            scope.spawn(|| {
                assert!(shared.try_lock().is_none());
                assert!(shared.try_lock_for(Duration::from_millis(5)).is_none());
            });
        });
        drop(held);
        assert_eq!(
            shared.try_lock_for(Duration::ZERO).map(|value| *value),
            Some(1)
        );
        assert_eq!(
            shared.try_lock_for(Duration::MAX).map(|value| *value),
            Some(1)
        );
    }

    #[test]
    fn only_one_thread_at_a_time_changes_the_value() {
        let shared = Mutex::new(0_u32);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..5_000 {
                        let mut value = shared.lock();
                        *value = std::hint::black_box(*value) + 1;
                    }
                });
            }
        });
        assert_eq!(*shared.lock(), 20_000);
    }
}
