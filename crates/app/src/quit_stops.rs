use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Instant;

use parking_lot::Mutex;

type Job = Box<dyn FnOnce() + Send>;

pub(crate) struct Stops {
    ended: Sender<()>,
    waiting: Receiver<()>,
    asked: usize,
    others: Vec<Ends>,
}

#[derive(Clone)]
pub(crate) struct StillRuns {
    _until_dropped: Sender<()>,
}

pub(crate) struct Ends(Receiver<()>);

pub(crate) fn one_that_runs() -> (StillRuns, Ends) {
    let (_until_dropped, ends) = channel();
    (StillRuns { _until_dropped }, Ends(ends))
}

impl Ends {
    pub(crate) fn by(&self, deadline: Instant) -> bool {
        let left = deadline.saturating_duration_since(Instant::now());
        self.0.recv_timeout(left) == Err(RecvTimeoutError::Disconnected)
    }
}

impl Stops {
    pub(crate) fn new() -> Self {
        let (ended, waiting) = channel();
        Stops {
            ended,
            waiting,
            asked: 0,
            others: Vec::new(),
        }
    }

    pub(crate) fn stop_on_a_thread(
        &mut self,
        name: &'static str,
        stop: impl FnOnce() -> bool + Send + 'static,
    ) {
        self.ask(stop, |job| {
            crate::counted::thread_under(name, crate::counted::token(), job)
        });
    }

    fn ask(
        &mut self,
        stop: impl FnOnce() -> bool + Send + 'static,
        start: impl FnOnce(Job) -> std::io::Result<()>,
    ) {
        let ended = self.ended.clone();
        self.asked += 1;
        let started = start(Box::new(move || {
            if stop() {
                let _ = ended.send(());
            }
        }));
        if let Err(problem) = started {
            log::warn!("no thread started to stop something at quit: {problem}");
        }
    }

    pub(crate) fn wait_for(&mut self, one: Ends) {
        self.others.push(one);
    }

    pub(crate) fn ended_by(self, deadline: Instant) -> bool {
        drop(self.ended);
        let stopped = (0..self.asked).all(|_| {
            let left = deadline.saturating_duration_since(Instant::now());
            self.waiting.recv_timeout(left).is_ok()
        });
        stopped && self.others.iter().all(|one| one.by(deadline))
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Stopped {
    #[default]
    NotYet,
    LeftRunning,
    Everything,
}

#[derive(Default)]
pub(crate) struct OneStopAtATime {
    stopped: Mutex<Stopped>,
}

impl OneStopAtATime {
    pub(crate) fn stop_by(&self, deadline: Instant, stop: impl FnOnce() -> bool) -> bool {
        let Some(mut stopped) = self.stopped.try_lock_until(deadline) else {
            return false;
        };
        let before = std::mem::replace(&mut *stopped, Stopped::LeftRunning);
        let ended = stop() && before != Stopped::LeftRunning;
        if ended {
            *stopped = Stopped::Everything;
        }
        ended
    }

    pub(crate) fn finished_by(&self, deadline: Instant) -> bool {
        let stopped = self.stopped.try_lock_until(deadline);
        stopped.is_some_and(|stopped| *stopped == Stopped::Everything)
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Stop {
        Ends,
        SaysItStillRuns,
        Panics,
        NeverStarts,
    }

    const STOPS: [Stop; 4] = [
        Stop::Ends,
        Stop::SaysItStillRuns,
        Stop::Panics,
        Stop::NeverStarts,
    ];
    const ORDERS: [[usize; 3]; 6] = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];

    fn stop_service(how: Stop, runs: &AtomicBool) -> bool {
        match how {
            Stop::Ends => runs.store(false, Ordering::Release),
            Stop::Panics => resume_unwind(Box::new("a stop that panics")),
            Stop::SaysItStillRuns | Stop::NeverStarts => {}
        }
        how == Stop::Ends
    }

    fn says_everything_ended(hows: &[Stop], order: [usize; 3], done_in_time: usize) -> bool {
        let runs: Vec<_> = hows
            .iter()
            .map(|_| Arc::new(AtomicBool::new(true)))
            .collect();
        let mut stops = Stops::new();
        let mut jobs: Vec<Option<Job>> = Vec::new();
        for (how, runs) in hows.iter().copied().zip(&runs) {
            let runs = Arc::clone(runs);
            let mut started = None;
            stops.ask(
                move || stop_service(how, &runs),
                |job| {
                    if how == Stop::NeverStarts {
                        return Err(std::io::Error::other("no thread"));
                    }
                    started = Some(job);
                    Ok(())
                },
            );
            jobs.push(started);
        }
        let mut in_order = order.into_iter().filter(|at| *at < hows.len());
        for at in in_order.by_ref().take(done_in_time) {
            if let Some(job) = jobs[at].take() {
                let _ = catch_unwind(AssertUnwindSafe(job));
            }
        }
        let ended = stops.ended_by(Instant::now());
        let one_runs = runs.iter().any(|runs| runs.load(Ordering::Acquire));
        assert_eq!(
            ended, !one_runs,
            "{hows:?} in the order {order:?}, {done_in_time} done in time"
        );
        for job in in_order.filter_map(|at| jobs[at].take()) {
            let _ = catch_unwind(AssertUnwindSafe(job));
        }
        ended
    }

    #[test]
    fn no_order_of_stops_says_everything_ended_while_one_still_runs() {
        let mut said = [0, 0];
        for count in 0..=3 {
            for pick in 0..STOPS.len().pow(count) {
                let hows: Vec<_> = (0..count)
                    .map(|at| STOPS[pick / STOPS.len().pow(at) % STOPS.len()])
                    .collect();
                for order in ORDERS {
                    for done_in_time in 0..=hows.len() {
                        let ended = says_everything_ended(&hows, order, done_in_time);
                        said[usize::from(ended)] += 1;
                    }
                }
            }
        }
        assert_eq!(said, [1854, 24]);
    }

    #[test]
    fn a_quit_without_a_thread_waits_for_the_stop_already_under_way() {
        let one = &OneStopAtATime::default();
        let (inside, began) = channel();
        let (finish, finishing) = channel::<()>();
        let saved = &AtomicBool::new(false);
        std::thread::scope(move |scope| {
            scope.spawn(move || {
                one.stop_by(Instant::now() + Duration::from_secs(60), || {
                    inside.send(()).unwrap();
                    finishing.recv().unwrap();
                    saved.store(true, Ordering::Release);
                    true
                })
            });
            began.recv().unwrap();
            assert!(!one.finished_by(Instant::now()), "no time left");
            finish.send(()).unwrap();
            assert!(one.finished_by(Instant::now() + Duration::from_secs(60)));
            assert!(
                saved.load(Ordering::Acquire),
                "it left before the save was done"
            );
        });
    }

    #[test]
    fn looking_at_a_stop_that_never_started_changes_nothing() {
        let one = OneStopAtATime::default();
        assert!(!one.finished_by(Instant::now()), "nothing was stopped yet");
        assert!(one.stop_by(Instant::now(), || true));
        assert!(one.finished_by(Instant::now()));
        assert!(!one.stop_by(Instant::now(), || false));
        assert!(!one.finished_by(Instant::now()));
        assert!(!one.stop_by(Instant::now(), || true), "what is left stays");
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Work {
        EndsBefore,
        PanicsBefore,
        EndsAfter,
    }

    #[test]
    fn nothing_counts_as_ended_while_work_that_was_under_way_still_runs() {
        use Work::{EndsAfter, EndsBefore, PanicsBefore};
        let works = [EndsBefore, PanicsBefore, EndsAfter];
        for how in STOPS {
            for count in 0..=4 {
                for pick in 0..works.len().pow(count) {
                    let mut stops = Stops::new();
                    let mut late = Vec::new();
                    let picked: Vec<_> = (0..count)
                        .map(|at| works[pick / works.len().pow(at) % works.len()])
                        .collect();
                    for pair in picked.chunks(2) {
                        let (runs, ends) = one_that_runs();
                        stops.wait_for(ends);
                        for work in pair {
                            let runs = runs.clone();
                            match work {
                                EndsBefore => drop(runs),
                                EndsAfter => late.push(runs),
                                PanicsBefore => {
                                    let _ = catch_unwind(AssertUnwindSafe(move || {
                                        let _runs = runs;
                                        resume_unwind(Box::new("work that panics"));
                                    }));
                                }
                            }
                        }
                    }
                    let runs = AtomicBool::new(true);
                    let stop = Arc::new(runs);
                    let stopping = Arc::clone(&stop);
                    stops.ask(
                        move || stop_service(how, &stopping),
                        |job| {
                            if how == Stop::NeverStarts {
                                return Err(std::io::Error::other("no thread"));
                            }
                            let _ = catch_unwind(AssertUnwindSafe(job));
                            Ok(())
                        },
                    );
                    let one_runs = stop.load(Ordering::Acquire) || picked.contains(&EndsAfter);
                    assert_eq!(
                        stops.ended_by(Instant::now()),
                        !one_runs,
                        "{how:?} {picked:?}"
                    );
                    drop(late);
                }
            }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Moment {
        BeforeItStops,
        BeforeItAnswers,
        AfterItAnswered,
    }

    #[test]
    fn overlapping_quits_never_say_everything_ended_while_a_service_runs() {
        use Moment::{AfterItAnswered, BeforeItAnswers, BeforeItStops};
        for how in STOPS {
            for second in [BeforeItStops, BeforeItAnswers, AfterItAnswered] {
                for third in [BeforeItStops, BeforeItAnswers, AfterItAnswered] {
                    let case = format!("{how:?}, second {second:?}, third {third:?}");
                    let one = OneStopAtATime::default();
                    let (runs, stopping) = (AtomicBool::new(true), AtomicBool::new(false));
                    let wrong = std::cell::Cell::new(false);
                    let checked = |answer: bool| {
                        let still_runs = runs.load(Ordering::Acquire);
                        wrong.set(wrong.get() || answer && still_runs);
                        answer
                    };
                    let other_quits = |now: Moment| {
                        checked(one.finished_by(Instant::now()));
                        for _ in [second, third].iter().filter(|moment| **moment == now) {
                            let answer = one.stop_by(Instant::now(), || {
                                let first_is_done = !stopping.load(Ordering::Acquire);
                                wrong.set(wrong.get() || !first_is_done);
                                true
                            });
                            checked(answer);
                        }
                    };
                    let first = catch_unwind(AssertUnwindSafe(|| {
                        one.stop_by(Instant::now(), || {
                            stopping.store(true, Ordering::Release);
                            other_quits(BeforeItStops);
                            let ended = stop_service(how, &runs);
                            other_quits(BeforeItAnswers);
                            ended
                        })
                    }));
                    stopping.store(false, Ordering::Release);
                    checked(first.unwrap_or(false));
                    other_quits(AfterItAnswered);
                    let last = one.stop_by(Instant::now() + Duration::from_secs(60), || true);
                    assert_eq!(checked(last), how == Stop::Ends, "{case}");
                    assert_eq!(one.finished_by(Instant::now()), last, "{case}");
                    assert!(!wrong.get(), "{case}");
                }
            }
        }
    }
}
