use std::cell::RefCell;
use std::sync::Weak;
use std::time::Duration;

use crate::coordinator::AppCoordinator;

type Job = Box<dyn FnOnce()>;

#[derive(Default)]
struct Held {
    now: Duration,
    waiting: Vec<(Duration, Job)>,
    refuses_next: bool,
    hold_posts: bool,
}

thread_local! {
    static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
}

pub(crate) struct HeldClock;

impl HeldClock {
    pub(crate) fn start() -> Self {
        HELD.set(Some(Held::default()));
        Self
    }

    pub(crate) fn for_posts() -> Self {
        HELD.set(Some(Held {
            hold_posts: true,
            ..Held::default()
        }));
        Self
    }

    pub(crate) fn refuse_next(&self) {
        HELD.with_borrow_mut(|held| held.as_mut().unwrap().refuses_next = true);
    }

    pub(crate) fn waiting(&self) -> usize {
        HELD.with_borrow(|held| held.as_ref().map_or(0, |held| held.waiting.len()))
    }

    pub(crate) fn advance(&self, by: Duration) {
        let until = HELD.with_borrow(|held| held.as_ref().unwrap().now + by);
        while let Some(job) = HELD.with_borrow_mut(|held| next_due(held.as_mut().unwrap(), until)) {
            job();
        }
    }
}

impl Drop for HeldClock {
    fn drop(&mut self) {
        HELD.set(None);
    }
}

fn next_due(held: &mut Held, until: Duration) -> Option<Job> {
    let due = held.waiting.iter().map(|(due, _)| *due).min();
    let Some(due) = due.filter(|due| *due <= until) else {
        held.now = until;
        return None;
    };
    held.now = due;
    let first = held.waiting.iter().position(|(at, _)| *at == due)?;
    Some(held.waiting.remove(first).1)
}

pub(crate) fn schedule(wait: Duration, job: impl FnOnce() + Send + 'static) -> bool {
    if HELD.with_borrow(|held| held.as_ref().is_some_and(|clock| clock.hold_posts)) {
        hold_unless_refused(wait, job)
    } else {
        telemetry::counted::schedule(wait, job)
    }
}

pub(crate) fn holds() -> bool {
    HELD.with_borrow(Option::is_some)
}

pub(crate) fn hold(wait: Duration, job: impl FnOnce() + 'static) {
    HELD.with_borrow_mut(|held| {
        let held = held.as_mut().unwrap();
        held.waiting.push((held.now + wait, Box::new(job)));
    });
}

pub(crate) fn hold_unless_refused(wait: Duration, job: impl FnOnce() + 'static) -> bool {
    let refused =
        HELD.with_borrow_mut(|held| std::mem::take(&mut held.as_mut().unwrap().refuses_next));
    if !refused {
        hold(wait, job);
    }
    !refused
}

pub(crate) fn hold_for(
    me: Weak<AppCoordinator>,
    wait: Duration,
    job: impl FnOnce(&AppCoordinator) + 'static,
) {
    hold(wait, move || {
        if let Some(me) = me.upgrade() {
            job(&me);
        }
    });
}

#[test]
fn held_work_runs_in_order_and_only_when_its_time_has_come() {
    let clock = HeldClock::start();
    let ran = std::rc::Rc::new(RefCell::new(Vec::new()));
    for wait in [2, 1, 3] {
        let ran = std::rc::Rc::clone(&ran);
        hold(Duration::from_secs(wait), move || {
            ran.borrow_mut().push(wait);
            if wait == 1 {
                hold(Duration::from_secs(1), move || ran.borrow_mut().push(10));
            }
        });
    }
    clock.advance(Duration::from_millis(999));
    assert_eq!(*ran.borrow(), Vec::<u64>::new());
    clock.advance(Duration::from_millis(1_001));
    assert_eq!(*ran.borrow(), [1, 2, 10]);
    assert_eq!(clock.waiting(), 1);
    drop(clock);
    assert!(!holds());
}
