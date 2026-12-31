use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

pub(crate) static RUNNER_SCANS: AtomicUsize = AtomicUsize::new(0);
pub(crate) const LIMIT: usize = 16;
pub(crate) const DEADLINE: Duration = Duration::from_secs(2);
const LOOK: Duration = Duration::from_millis(20);

struct ScanSlot(&'static AtomicUsize);

impl Drop for ScanSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

pub(crate) fn within<T: Send + 'static>(
    running: &'static AtomicUsize,
    limit: usize,
    deadline: Duration,
    left: &dyn Fn() -> bool,
    work: impl FnOnce(&AtomicBool) -> T + Send + 'static,
) -> Option<T> {
    let taken = running.fetch_add(1, Ordering::AcqRel);
    let slot = ScanSlot(running);
    if taken >= limit {
        return None;
    }
    let (sender, finished) = std::sync::mpsc::sync_channel(1);
    let carried = crate::counted::carried();
    let given_up = Arc::new(AtomicBool::new(false));
    let told = given_up.clone();
    std::thread::Builder::new()
        .name("ardia-runner-scan".into())
        .spawn(move || {
            let _counting = carried.enter();
            let found = work(&told);
            drop(slot);
            let _ = sender.send(found);
        })
        .ok()?;
    let by = Instant::now() + deadline;
    loop {
        let wait = by.saturating_duration_since(Instant::now());
        match finished.recv_timeout(wait.min(LOOK)) {
            Ok(found) => return Some(found),
            Err(RecvTimeoutError::Timeout) if !wait.is_zero() && !left() => {}
            Err(_) => {
                given_up.store(true, Ordering::Release);
                return None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stuck_scan_is_left_behind_and_told_to_stop_as_soon_as_the_program_leaves() {
        let running: &'static AtomicUsize = Box::leak(Box::default());
        let long = Duration::from_secs(3600);
        let (release, held) = std::sync::mpsc::channel::<()>();
        let (tell, told) = std::sync::mpsc::channel();
        let looks = std::cell::Cell::new(0);
        let left = || looks.replace(looks.get() + 1) == 2;
        let found = within(running, 1, long, &left, move |given_up| {
            let _ = held.recv();
            let _ = tell.send(given_up.load(Ordering::Acquire));
        });
        assert_eq!(found, None);
        assert_eq!(looks.get(), 3);
        assert_eq!(running.load(Ordering::Acquire), 1, "it still has its slot");
        release.send(()).unwrap();
        assert_eq!(told.recv(), Ok(true));
        assert_eq!(within(running, 9, long, &|| false, |_| 7), Some(7));
    }
}
