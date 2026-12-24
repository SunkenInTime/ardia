use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Instant;

use crate::quit_steps::{SUMMARY_BEFORE_LIMIT, Step, Steps};

const UNARMED: u8 = 0;
const PENDING: u8 = 1;
const DONE: u8 = 2;
const FIRED: u8 = 3;

static STATE: AtomicU8 = AtomicU8::new(UNARMED);
static QUIT: parking_lot::Mutex<Quit> = parking_lot::Mutex::new(Quit {
    deadline: None,
    open: Steps::none(),
});

struct Quit {
    deadline: Option<Instant>,
    open: Steps,
}

pub fn deadline() -> Option<Instant> {
    QUIT.lock().deadline
}

pub(crate) fn during<R>(step: Step, work: impl FnOnce() -> R) -> R {
    struct Open(Step);
    impl Drop for Open {
        fn drop(&mut self) {
            QUIT.lock().open.end(self.0);
        }
    }
    log::info!("[quit] {}", step.name());
    QUIT.lock().open.begin(step, Instant::now());
    let _open = Open(step);
    work()
}

fn log_open_steps() {
    let summary = QUIT.lock().open.summary(Instant::now());
    log::warn!("[quit] {summary}");
    crate::logging::flush();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Armed {
    Now,
    Already,
    Missing,
}

pub fn arm(deadline: Instant, exit_code: i32) -> Armed {
    if STATE
        .compare_exchange(UNARMED, PENDING, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Armed::Already;
    }
    QUIT.lock().deadline = Some(deadline);
    let carried = crate::counted::carried();
    let spawned = std::thread::Builder::new()
        .name("ardia-shutdown-watchdog".into())
        .spawn(move || {
            let _counting = carried.enter();
            for at in [deadline - SUMMARY_BEFORE_LIMIT, deadline] {
                loop {
                    let now = Instant::now();
                    if now >= at {
                        break;
                    }
                    std::thread::sleep(at - now);
                }
                if at < deadline && STATE.load(Ordering::Acquire) == PENDING {
                    log_open_steps();
                }
            }
            fire(exit_code);
        });
    if spawned.is_ok() {
        Armed::Now
    } else {
        Armed::Missing
    }
}

fn fire(exit_code: i32) {
    if STATE
        .compare_exchange(PENDING, FIRED, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        crate::platform::ending::end_process(exit_code)
    }
}

pub fn finished_by(deadline: Instant) -> bool {
    if Instant::now() > deadline {
        return false;
    }
    match STATE.compare_exchange(PENDING, DONE, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => true,
        Err(state) => state == UNARMED || state == DONE,
    }
}

pub fn conclude(exit_code: i32) {
    match STATE.load(Ordering::Acquire) {
        DONE | UNARMED => {}
        FIRED => crate::platform::ending::end_process(exit_code),
        _ => {
            fire(exit_code);
            if STATE.load(Ordering::Acquire) != DONE {
                crate::platform::ending::end_process(exit_code)
            }
        }
    }
}
