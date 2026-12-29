use std::cell::RefCell;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::clock::Clock;
use crate::ipc::ControlError;

pub const ANSWER_MARGIN: Duration = Duration::from_millis(250);

#[derive(Clone, Debug)]
pub struct Ticket {
    deadline: Instant,
    abandoned: Arc<AtomicBool>,
    clock: Clock,
}

impl Ticket {
    pub fn admitted(clock: Clock, wait: Duration, abandoned: Arc<AtomicBool>) -> Self {
        Self {
            deadline: clock.now() + wait.saturating_sub(ANSWER_MARGIN),
            abandoned,
            clock,
        }
    }

    pub fn live(&self) -> bool {
        !self.abandoned.load(Ordering::Acquire) && self.clock.now() < self.deadline
    }

    pub fn deadline(&self) -> Instant {
        self.deadline
    }

    pub fn left(&self) -> Duration {
        self.deadline.saturating_duration_since(self.clock.now())
    }
}

#[must_use]
pub struct WriteToken(());

pub fn admit_write() -> Result<WriteToken, ControlError> {
    check_write(current().as_ref())?;
    Ok(WriteToken(()))
}

pub(crate) fn check_write(ticket: Option<&Ticket>) -> Result<(), ControlError> {
    if ticket.is_none_or(Ticket::live) {
        Ok(())
    } else {
        Err(ControlError::new(
            "failed",
            crate::control_protocol::NO_ANSWER_IN_TIME,
        ))
    }
}

thread_local! {
    static CURRENT: RefCell<Vec<Option<Ticket>>> = const { RefCell::new(Vec::new()) };
}

struct Restore {
    pushed: bool,
}

impl Drop for Restore {
    fn drop(&mut self) {
        if self.pushed {
            let _ = CURRENT.try_with(|stack| {
                stack.borrow_mut().pop();
            });
        }
    }
}

pub fn current() -> Option<Ticket> {
    CURRENT
        .try_with(|stack| stack.borrow().last().cloned().flatten())
        .ok()
        .flatten()
}

pub fn live() -> bool {
    current().is_none_or(|ticket| ticket.live())
}

pub fn under<R>(ticket: Option<Ticket>, run: impl FnOnce() -> R) -> R {
    let pushed = CURRENT
        .try_with(|stack| stack.borrow_mut().push(ticket))
        .is_ok();
    let _restore = Restore { pushed };
    run()
}

pub fn carried<F: Future>(ticket: Option<Ticket>, future: F) -> impl Future<Output = F::Output> {
    let mut future = Box::pin(future);
    std::future::poll_fn(move |cx| under(ticket.clone(), || future.as_mut().poll(cx)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ticket_dies_when_abandoned_or_past_its_deadline_and_follows_its_futures() {
        let clock = Clock::default();
        let abandoned = Arc::new(AtomicBool::new(false));
        let ticket = Ticket::admitted(clock, Duration::from_secs(10), abandoned.clone());
        assert!(live(), "outside a request nothing is refused");
        under(Some(ticket.clone()), || assert!(admit_write().is_ok()));
        let carried_live = carried(Some(ticket), async { live() });
        abandoned.store(true, Ordering::Release);
        assert!(!futures::executor::block_on(carried_live));
        assert!(live(), "the ticket ends with its scope");
    }

    #[test]
    fn a_write_starts_only_before_the_deadline_on_the_injected_clock() {
        let clock = Clock::default();
        let start = Instant::now();
        let at = Arc::new(parking_lot::Mutex::new(start));
        let reading = at.clone();
        clock.set(move || *reading.lock());
        let ticket = Ticket::admitted(clock, Duration::from_secs(1), Arc::default());
        under(Some(ticket.clone()), || assert!(admit_write().is_ok()));
        *at.lock() = start + Duration::from_secs(1) - ANSWER_MARGIN;
        under(Some(ticket), || {
            assert!(
                admit_write().is_err(),
                "the margin before the deadline starts no write"
            );
        });
    }
}
