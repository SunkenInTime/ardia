use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const RECHECK_AFTER_SLEEP: Duration = Duration::from_secs(3600);
const UNIX_EPOCH_TICKS: i64 = 116_444_736_000_000_000;

fn until_recheck(oldest: Option<Duration>, lifetime: Duration) -> Option<Duration> {
    oldest.map(|age| lifetime.saturating_sub(age).min(RECHECK_AFTER_SLEEP))
}

pub(crate) fn expiry_ticks(shown_at: SystemTime, lifetime: Duration) -> i64 {
    let expires = (shown_at + lifetime)
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    UNIX_EPOCH_TICKS + (expires.as_nanos() / 100) as i64
}

pub(crate) fn next_job<T, S>(
    inbox: &Receiver<T>,
    shown: &mut VecDeque<S>,
    lifetime: Duration,
    age: impl Fn(&S) -> Duration,
    mut expire: impl FnMut(S),
) -> Result<T, RecvTimeoutError> {
    let job = match until_recheck(shown.front().map(&age), lifetime) {
        Some(left) => inbox.recv_timeout(left),
        None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
    };
    while let Some(expired) = shown.pop_front_if(|item| age(item) >= lifetime) {
        expire(expired);
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::mpsc;

    const DAY: Duration = Duration::from_secs(24 * 3600);

    #[test]
    fn a_shown_toast_wakes_its_worker_hourly_and_no_toast_never_does() {
        let mut age = Duration::ZERO;
        let mut wakes = 0;
        while age < DAY {
            age += until_recheck(Some(age), DAY).expect("a shown toast expires");
            wakes += 1;
        }
        assert_eq!((wakes, age), (24, DAY));
        assert_eq!(until_recheck(None, DAY), None);
    }

    #[test]
    fn a_toast_that_expired_during_the_wait_is_gone_before_its_click_is_handled() {
        let (jobs, inbox) = mpsc::channel();
        let mut shown = VecDeque::from(["old", "new"]);
        let asleep = Cell::new(false);
        let age = |toast: &&str| match (*toast, asleep.replace(true)) {
            ("old", true) => DAY,
            _ => DAY / 2,
        };
        let mut expired = Vec::new();
        jobs.send("click").unwrap();
        let job = next_job(&inbox, &mut shown, DAY, age, |toast| expired.push(toast));
        assert_eq!(job, Ok("click"));
        assert_eq!((expired, shown), (vec!["old"], VecDeque::from(["new"])));
    }

    #[test]
    fn an_expired_toast_and_a_closed_inbox_end_the_wait() {
        let (jobs, inbox) = mpsc::channel::<()>();
        let mut shown = VecDeque::from([DAY]);
        let mut wait = || next_job(&inbox, &mut shown, DAY, |age| *age, drop);
        assert_eq!(wait(), Err(RecvTimeoutError::Timeout));
        drop(jobs);
        assert_eq!(wait(), Err(RecvTimeoutError::Disconnected));
    }

    #[test]
    fn windows_is_told_to_drop_a_toast_a_lifetime_after_it_was_shown() {
        let last_day_of_2023 = UNIX_EPOCH + Duration::from_secs(1_703_980_800);
        assert_eq!(expiry_ticks(last_day_of_2023, DAY), 133_485_408_000_000_000);
    }
}
