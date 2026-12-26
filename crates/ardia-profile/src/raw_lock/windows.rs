use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use ardia_platform::scheduling::{ThreadRole, runs_low};
use parking_lot::lock_api::{GuardNoSend, RawMutex, RawMutexTimed};
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Threading::{
    GetCurrentThreadId, INFINITE, OpenThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
    THREAD_SET_LIMITED_INFORMATION, WaitOnAddress, WakeByAddressAll,
};

#[path = "lending.rs"]
mod lending;
use lending::{FREE, Give, HELD, LEND_DONE, Loans, Take, give, held_by_low, is_low, take};

const LOOKS_BEFORE_SLEEPING: u32 = 100;

thread_local! {
    static LOANS: Cell<Loans> = const { Cell::new(Loans::NONE) };
}

pub struct RawLock(AtomicU64);

fn me() -> u64 {
    if runs_low() {
        held_by_low(unsafe { GetCurrentThreadId() })
    } else {
        HELD
    }
}

fn raise(thread: u32) {
    unsafe {
        let thread = OpenThread(THREAD_SET_LIMITED_INFORMATION, 0, thread);
        if !thread.is_null() {
            SetThreadPriority(thread, THREAD_PRIORITY_ABOVE_NORMAL);
            CloseHandle(thread);
        }
    }
}

impl RawLock {
    fn swap(&self, seen: u64, to: u64) -> Result<u64, u64> {
        self.0
            .compare_exchange(seen, to, Ordering::Acquire, Ordering::Relaxed)
    }

    fn sleep_while(&self, seen: u64, limit: u32) {
        unsafe { WaitOnAddress(self.0.as_ptr().cast(), (&raw const seen).cast(), 8, limit) };
    }

    fn wake_all(&self) {
        unsafe { WakeByAddressAll(self.0.as_ptr().cast()) };
    }

    fn took(me: u64) {
        if is_low(me) {
            LOANS.set(LOANS.get().took());
        }
    }

    #[cold]
    fn lock_slowly(&self, me: u64, until: Option<Instant>) -> bool {
        for _ in 0..LOOKS_BEFORE_SLEEPING {
            if self.0.load(Ordering::Relaxed) == FREE {
                break;
            }
            std::hint::spin_loop();
        }
        loop {
            let seen = self.0.load(Ordering::Relaxed);
            let left = until.map(|at| at.saturating_duration_since(Instant::now()));
            match take(seen, me) {
                Take::Hold(to) => {
                    if self.swap(seen, to).is_ok() {
                        Self::took(me);
                        return true;
                    }
                }
                _ if left == Some(Duration::ZERO) => return false,
                Take::Await(to) => {
                    let _ = self.swap(seen, to);
                }
                Take::Lend(to, holder) => {
                    if self.swap(seen, to).is_ok() {
                        raise(holder);
                        self.0.fetch_xor(LEND_DONE, Ordering::Release);
                        self.wake_all();
                    }
                }
                Take::Sleep => {
                    let limit = left.map_or(INFINITE, |left| {
                        u32::try_from(left.as_millis() + 1)
                            .map_or(INFINITE - 1, |limit| limit.min(INFINITE - 1))
                    });
                    self.sleep_while(seen, limit);
                }
            }
        }
    }
}

unsafe impl RawMutex for RawLock {
    const INIT: Self = RawLock(AtomicU64::new(FREE));

    type GuardMarker = GuardNoSend;

    #[inline]
    fn lock(&self) {
        let me = me();
        if self.swap(FREE, me).is_ok() {
            Self::took(me);
        } else {
            self.lock_slowly(me, None);
        }
    }

    #[inline]
    fn try_lock(&self) -> bool {
        let me = me();
        let took = self.swap(FREE, me).is_ok();
        if took {
            Self::took(me);
        }
        took
    }

    #[inline]
    unsafe fn unlock(&self) {
        loop {
            let seen = self.0.load(Ordering::Acquire);
            match give(seen) {
                Give::LenderFirst => self.sleep_while(seen, INFINITE),
                Give::Free { wake, lent } => {
                    if self
                        .0
                        .compare_exchange(seen, FREE, Ordering::Release, Ordering::Relaxed)
                        .is_err()
                    {
                        continue;
                    }
                    if wake {
                        self.wake_all();
                    }
                    if is_low(seen) {
                        let (loans, lower) = LOANS.get().gave(lent);
                        LOANS.set(loans);
                        if lower && runs_low() {
                            ThreadRole::Utility.apply();
                        }
                    }
                    return;
                }
            }
        }
    }
}

unsafe impl RawMutexTimed for RawLock {
    type Duration = Duration;
    type Instant = Instant;

    fn try_lock_for(&self, wait: Duration) -> bool {
        self.try_lock() || self.lock_slowly(me(), Instant::now().checked_add(wait))
    }

    fn try_lock_until(&self, until: Instant) -> bool {
        self.try_lock() || self.lock_slowly(me(), Some(until))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};

    use ardia_platform::scheduling::ThreadRole;
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, GetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
        THREAD_PRIORITY_BELOW_NORMAL,
    };

    use crate::strict::Mutex;

    const GIVES_UP: Duration = Duration::from_secs(20);

    fn priority() -> i32 {
        unsafe { GetThreadPriority(GetCurrentThread()) }
    }

    fn until_raised() -> i32 {
        let from = Instant::now();
        while priority() < THREAD_PRIORITY_ABOVE_NORMAL && from.elapsed() < GIVES_UP {
            std::thread::sleep(Duration::from_millis(1));
        }
        priority()
    }

    #[test]
    fn a_low_holder_is_raised_while_an_urgent_thread_waits_and_goes_back_after() {
        let shared = Arc::new(Mutex::new(()));
        let held = Arc::clone(&shared);
        let (tell, taken) = mpsc::channel();
        let holder = std::thread::spawn(move || {
            ThreadRole::Utility.apply();
            let guard = held.lock();
            let alone = priority();
            tell.send(()).unwrap();
            let wanted = until_raised();
            drop(guard);
            [alone, wanted, priority()]
        });
        taken.recv().unwrap();
        std::thread::spawn(move || drop(shared.lock()))
            .join()
            .unwrap();
        assert_eq!(
            holder.join().unwrap(),
            [
                THREAD_PRIORITY_BELOW_NORMAL,
                THREAD_PRIORITY_ABOVE_NORMAL,
                THREAD_PRIORITY_BELOW_NORMAL
            ]
        );
    }

    #[test]
    fn a_low_thread_that_waits_raises_nobody() {
        let shared = Mutex::new(());
        std::thread::scope(|scope| {
            scope.spawn(|| {
                ThreadRole::Utility.apply();
                let guard = shared.lock();
                let waiter = scope.spawn(|| {
                    ThreadRole::Utility.apply();
                    shared.try_lock_for(Duration::from_millis(20)).is_none()
                });
                assert!(waiter.join().unwrap());
                assert_eq!(priority(), THREAD_PRIORITY_BELOW_NORMAL);
                drop(guard);
            });
        });
    }

    #[test]
    fn a_wait_that_is_already_over_raises_nobody() {
        let shared = Mutex::new(());
        std::thread::scope(|scope| {
            scope.spawn(|| {
                ThreadRole::Utility.apply();
                let guard = shared.lock();
                let waiter = scope.spawn(|| {
                    shared.try_lock_until(Instant::now()).is_none()
                        && shared.try_lock_for(Duration::ZERO).is_none()
                });
                assert!(waiter.join().unwrap());
                assert_eq!(priority(), THREAD_PRIORITY_BELOW_NORMAL);
                drop(guard);
            });
        });
    }

    #[test]
    fn a_limited_wait_gives_up_on_a_held_lock_and_takes_a_free_one() {
        let shared = Mutex::new(1);
        let held = shared.lock();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                assert!(shared.try_lock().is_none());
                assert!(shared.try_lock_for(Duration::from_millis(5)).is_none());
                assert!(shared.try_lock_until(Instant::now()).is_none());
            });
        });
        drop(held);
        for wait in [Duration::ZERO, Duration::MAX] {
            assert_eq!(shared.try_lock_for(wait).map(|value| *value), Some(1));
        }
    }

    #[test]
    fn only_one_thread_at_a_time_changes_the_value_whatever_its_priority() {
        let shared = Mutex::new(0_u32);
        std::thread::scope(|scope| {
            for turn in 0..6 {
                let shared = &shared;
                scope.spawn(move || {
                    match turn % 3 {
                        0 => ThreadRole::Utility.apply(),
                        1 => ThreadRole::Interactive.apply(),
                        _ => true,
                    };
                    let before = priority();
                    for _ in 0..5_000 {
                        let mut value = shared.lock();
                        *value = std::hint::black_box(*value) + 1;
                    }
                    assert_eq!(priority(), before);
                });
            }
        });
        assert_eq!(*shared.lock(), 30_000);
    }
}
