pub(crate) struct IfItCrashes<F: FnMut()>(pub(crate) F);

impl<F: FnMut()> Drop for IfItCrashes<F> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            (self.0)();
        }
    }
}

#[cfg(test)]
#[test]
fn it_runs_after_a_crash_and_never_after_a_normal_end() {
    use std::panic::{catch_unwind, resume_unwind};
    use std::sync::atomic::{AtomicUsize, Ordering};
    let runs = AtomicUsize::new(0);
    let work = |crashes: bool| {
        let _counted = IfItCrashes(|| {
            runs.fetch_add(1, Ordering::Relaxed);
        });
        if crashes {
            resume_unwind(Box::new("told to crash"));
        }
    };
    work(false);
    assert_eq!(runs.load(Ordering::Relaxed), 0);
    assert!(catch_unwind(|| work(true)).is_err());
    assert_eq!(runs.load(Ordering::Relaxed), 1);
}
