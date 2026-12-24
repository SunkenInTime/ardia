use std::time::Instant;

use parking_lot::Mutex;

static LAST: Mutex<Option<Instant>> = Mutex::new(None);

pub(crate) fn note() {
    *LAST.lock() = Some(Instant::now());
}

#[cfg(windows)]
pub(crate) fn any_within(time: std::time::Duration) -> bool {
    LAST.lock().is_some_and(|last| last.elapsed() < time)
}

#[cfg(all(test, windows))]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_call_counts_only_for_a_while() {
        note();
        assert!(any_within(Duration::from_secs(60)));
        assert!(!any_within(Duration::ZERO));
    }
}
