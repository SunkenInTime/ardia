#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreadRole {
    Interactive,
    Utility,
    SharesLocks,
}

impl ThreadRole {
    pub fn apply(self) -> bool {
        self.try_apply().is_ok()
    }

    pub fn try_apply(self) -> std::io::Result<()> {
        crate::native::set_thread_role(self)?;
        RUNS_LOW.set(self == ThreadRole::Utility);
        Ok(())
    }
}

thread_local! {
    static RUNS_LOW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[inline]
pub fn runs_low() -> bool {
    RUNS_LOW.get()
}

pub fn background<T>(work: impl FnOnce() -> T) -> impl FnOnce() -> T {
    move || {
        ThreadRole::Utility.apply();
        work()
    }
}

pub struct BackgroundThread {
    thread: std::thread::JoinHandle<()>,
    waits: std::sync::Mutex<Waits>,
}

#[derive(Default)]
struct Waits(usize);

impl Waits {
    fn begin<T>(&mut self, raise: impl FnOnce() -> T) -> T {
        self.0 += 1;
        raise()
    }

    fn end(&mut self, lower: impl FnOnce()) {
        self.0 -= 1;
        if self.0 == 0 {
            lower();
        }
    }
}

#[must_use = "the thread goes back to the background when this is dropped"]
pub struct Hurried<'a> {
    waited_for: &'a BackgroundThread,
    _raised: Option<crate::native::Raised>,
}

impl BackgroundThread {
    pub fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> std::io::Result<Self> {
        let named = std::thread::Builder::new().name(name.to_owned());
        let thread = crate::native::start_lowered(named, work)?;
        Ok(Self {
            thread,
            waits: std::sync::Mutex::default(),
        })
    }

    pub fn hurried(&self) -> Hurried<'_> {
        let raised = self
            .waits()
            .begin(|| crate::native::raise(&self.thread).ok());
        Hurried {
            waited_for: self,
            _raised: raised,
        }
    }

    #[cfg(any(test, feature = "test-hooks"))]
    pub fn waits_now(&self) -> usize {
        self.waits().0
    }

    pub fn join(self) -> std::thread::Result<()> {
        let _raised = crate::native::raise(&self.thread);
        self.thread.join()
    }

    fn waits(&self) -> std::sync::MutexGuard<'_, Waits> {
        self.waits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Drop for Hurried<'_> {
    fn drop(&mut self) {
        self.waited_for.waits().end(|| {
            let _ = crate::native::lower(&self.waited_for.thread);
        });
    }
}

pub fn drained<T>(work: impl FnOnce() -> T) -> T {
    crate::native::drained(work)
}

pub fn sample_interactively<T>(sample: impl FnOnce() -> T) -> Option<T> {
    with_sample_priority(ThreadRole::apply, sample)
}

fn with_sample_priority<T>(
    mut apply: impl FnMut(ThreadRole) -> bool,
    sample: impl FnOnce() -> T,
) -> Option<T> {
    if !apply(ThreadRole::Interactive) {
        return None;
    }
    struct Restore<F: FnMut(ThreadRole) -> bool>(F);
    impl<F: FnMut(ThreadRole) -> bool> Drop for Restore<F> {
        fn drop(&mut self) {
            (self.0)(ThreadRole::Utility);
        }
    }
    let _restore = Restore(apply);
    Some(sample())
}

#[cfg(any(test, kani))]
fn verify_sample_priority(granted: bool, captured: bool) {
    use std::cell::Cell;
    let role = Cell::new(ThreadRole::Utility);
    let mut transitions = 0;
    let result = with_sample_priority(
        |next| {
            transitions += 1;
            if next == ThreadRole::Interactive && !granted {
                return false;
            }
            assert_ne!(role.replace(next), next);
            true
        },
        || {
            assert_eq!(role.get(), ThreadRole::Interactive);
            captured
        },
    );
    assert_eq!(result, granted.then_some(captured));
    assert_eq!(transitions, if granted { 2 } else { 1 });
    assert_eq!(role.get(), ThreadRole::Utility);
}

#[cfg(any(test, kani))]
fn verify_waits(begins: impl IntoIterator<Item = bool>) {
    use std::cell::Cell;
    let raised = Cell::new(false);
    let mut waits = Waits::default();
    let mut waiting = 0;
    for begin in begins {
        if begin {
            waits.begin(|| raised.set(true));
            waiting += 1;
        } else if waiting > 0 {
            waits.end(|| raised.set(false));
            waiting -= 1;
        }
        assert_eq!(raised.get(), waiting > 0);
    }
}

#[cfg(kani)]
#[kani::proof]
#[kani::unwind(9)]
fn a_thread_is_raised_exactly_while_someone_waits() {
    verify_waits(kani::any::<[bool; 8]>());
}

#[test]
fn every_order_of_waits_keeps_the_thread_raised_exactly_while_someone_waits() {
    const STEPS: u32 = 14;
    for order in 0_u32..1 << STEPS {
        verify_waits((0..STEPS).map(|step| order >> step & 1 == 1));
    }
}

#[cfg(kani)]
#[kani::proof]
fn sampler_never_suspends_at_utility_priority() {
    verify_sample_priority(kani::any(), kani::any());
}

#[test]
fn sampling_requires_elevation_and_always_releases_it() {
    for granted in [false, true] {
        for captured in [false, true] {
            verify_sample_priority(granted, captured);
        }
    }
}

#[test]
fn a_thread_stays_hurried_until_the_last_wait_for_it_ends_however_it_ends() {
    let (end, ended) = std::sync::mpsc::channel::<()>();
    let thread = BackgroundThread::spawn("waited-for", move || {
        let _ = ended.recv();
    })
    .unwrap();
    let first = thread.hurried();
    let second = thread.hurried();
    drop(first);
    assert_eq!(thread.waits_now(), 1);
    drop(second);
    assert_eq!(thread.waits_now(), 0);
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _hurried = thread.hurried();
        panic!("the wait stops");
    }));
    assert!(stopped.is_err());
    assert_eq!(thread.waits_now(), 0);
    end.send(()).unwrap();
    thread.join().unwrap();
}
