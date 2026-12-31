use std::sync::atomic::{
    AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
    fence,
};
use std::time::Duration;

use crate::hist::{Histogram, Snapshot};
use crate::names::Span;

pub(crate) struct SpanStats {
    all: Histogram,
    main_count: AtomicU64,
    main_sum_us: AtomicU64,
    main_max_us: AtomicU64,
    background_count: AtomicU64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThreadWork {
    pub main_count: u64,
    pub main_sum_us: u64,
    pub main_max_us: u64,
    pub background_count: u64,
}

impl SpanStats {
    pub(crate) const fn new() -> Self {
        Self {
            all: Histogram::new(),
            main_count: AtomicU64::new(0),
            main_sum_us: AtomicU64::new(0),
            main_max_us: AtomicU64::new(0),
            background_count: AtomicU64::new(0),
        }
    }

    #[inline]
    pub(crate) fn record(&self, span: Span, awake: Duration, on_main: bool) {
        let us = u64::try_from(awake.as_micros()).unwrap_or(u64::MAX);
        #[cfg(test)]
        tests::step();
        if on_main && !span.measures_a_wait() {
            self.main_count.fetch_add(1, Relaxed);
            self.main_sum_us.fetch_add(us, Relaxed);
            self.main_max_us.fetch_max(us, Relaxed);
        } else {
            self.background_count.fetch_add(1, Relaxed);
        }
        fence(Release);
        #[cfg(test)]
        tests::step();
        self.all.record_us(us);
    }

    pub(crate) fn read(&self) -> (Snapshot, ThreadWork) {
        #[cfg(test)]
        tests::step();
        let all = self.all.snapshot();
        fence(Acquire);
        #[cfg(test)]
        tests::step();
        let work = ThreadWork {
            main_count: self.main_count.load(Relaxed),
            main_sum_us: self.main_sum_us.load(Relaxed),
            main_max_us: self.main_max_us.load(Relaxed),
            background_count: self.background_count.load(Relaxed),
        };
        (all, work)
    }

    #[cfg(test)]
    pub(crate) fn snapshot(&self) -> Snapshot {
        self.all.snapshot()
    }

    #[cfg(test)]
    pub(crate) fn count(&self) -> u64 {
        self.all.count()
    }

    #[cfg(test)]
    pub(crate) fn reset(&self) {
        self.all.reset();
        self.main_count.store(0, Relaxed);
        self.main_sum_us.store(0, Relaxed);
        self.main_max_us.store(0, Relaxed);
        self.background_count.store(0, Relaxed);
    }
}

impl Span {
    pub const fn measures_a_wait(self) -> bool {
        matches!(
            self,
            Span::EngineReply
                | Span::WebkitReply
                | Span::SettingsQuery
                | Span::FirstFrameMain
                | Span::FirstFrameSettings
                | Span::FirstFrameOnboarding
                | Span::FirstFrameLittle
        )
    }

    pub const fn thread_label(self, samples: u64, work: &ThreadWork) -> &'static str {
        if samples == 0 {
            "none"
        } else if self.measures_a_wait() {
            "wait"
        } else if work.main_count == 0 {
            "background"
        } else if work.background_count == 0 {
            "main"
        } else {
            "mixed"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hist::bucket_of;
    use std::cell::RefCell;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Condvar, Mutex};

    const STEPS: usize = 2;
    const ACTORS: usize = 3;
    const READER: usize = 2;

    struct Turns {
        order: Vec<usize>,
        at: Mutex<(usize, bool)>,
        moved: Condvar,
    }

    struct Seat {
        turns: Arc<Turns>,
        actor: usize,
        acting: bool,
    }

    impl Seat {
        fn yield_turn(&mut self) {
            if std::mem::take(&mut self.acting) {
                let mut at = self.turns.at.lock().unwrap();
                *at = (at.0 + 1, false);
                self.turns.moved.notify_all();
            }
        }

        fn take_turn(&mut self) {
            self.yield_turn();
            let at = self.turns.at.lock().unwrap();
            let mine = |at: &mut (usize, bool)| at.1 || self.turns.order[at.0] != self.actor;
            self.turns.moved.wait_while(at, mine).unwrap().1 = true;
            self.acting = true;
        }
    }

    thread_local! {
        static SEAT: RefCell<Option<Seat>> = const { RefCell::new(None) };
    }

    pub(super) fn step() {
        SEAT.with_borrow_mut(|seat| {
            if let Some(seat) = seat {
                seat.take_turn();
            }
        });
    }

    fn seated<T>(turns: &Arc<Turns>, actor: usize, work: impl FnOnce() -> T) -> T {
        SEAT.set(Some(Seat {
            turns: Arc::clone(turns),
            actor,
            acting: false,
        }));
        let made = work();
        SEAT.with_borrow_mut(|seat| seat.take().unwrap().yield_turn());
        made
    }

    fn every_order(so_far: &mut Vec<usize>, visit: &mut impl FnMut(&[usize])) {
        if so_far.len() == ACTORS * STEPS {
            return visit(so_far);
        }
        for actor in 0..ACTORS {
            if so_far.iter().filter(|taken| **taken == actor).count() < STEPS {
                so_far.push(actor);
                every_order(so_far, visit);
                so_far.pop();
            }
        }
    }

    #[test]
    fn in_every_order_of_two_samples_and_a_report_each_counted_sample_has_its_thread() {
        const SPAN: Span = Span::OmniboxQuery;
        const LENGTHS_US: [u64; READER] = [3, 700];
        for on_main in [[true, false], [true, true], [false, false]] {
            let mut orders = 0;
            every_order(&mut Vec::new(), &mut |order| {
                orders += 1;
                let stats = SpanStats::new();
                let turns = Arc::new(Turns {
                    order: order.to_vec(),
                    at: Mutex::new((0, false)),
                    moved: Condvar::new(),
                });
                let (all, work) = std::thread::scope(|scope| {
                    for (actor, us) in LENGTHS_US.into_iter().enumerate() {
                        let (stats, turns) = (&stats, &turns);
                        scope.spawn(move || {
                            let awake = Duration::from_micros(us);
                            seated(turns, actor, || stats.record(SPAN, awake, on_main[actor]));
                        });
                    }
                    seated(&turns, READER, || stats.read())
                });
                let counted = |main: bool| {
                    (0..READER)
                        .filter(|at| on_main[*at] == main)
                        .map(|at| u64::from(all.buckets[bucket_of(LENGTHS_US[at])]))
                        .sum::<u64>()
                };
                let named = format!("{on_main:?} {order:?} {work:?}");
                assert!(work.main_count >= counted(true), "{named}");
                assert!(work.background_count >= counted(false), "{named}");
                let label = SPAN.thread_label(all.count, &work);
                let right: &[&str] = match (counted(true), counted(false), on_main) {
                    (0, 0, _) => &["none"],
                    (_, _, [true, true]) => &["main"],
                    (_, _, [false, false]) => &["background"],
                    (_, 0, _) => &["main", "mixed"],
                    (0, _, _) => &["background", "mixed"],
                    _ => &["mixed"],
                };
                assert!(right.contains(&label), "{label} {named}");
                let (all, work) = stats.read();
                let main = on_main.iter().filter(|main| **main).count() as u64;
                assert_eq!((all.count, work.main_count), (2, main), "{named}");
                assert_eq!(work.background_count, 2 - main, "{named}");
            });
            assert_eq!(orders, 90);
        }
    }

    #[test]
    fn a_report_taken_while_a_span_ends_never_names_a_thread_it_did_not_run_on() {
        for (on_main, thread) in [(true, "main"), (false, "background")] {
            let stats = SpanStats::new();
            let stop = AtomicBool::new(false);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    while !stop.load(Relaxed) {
                        stats.record(Span::OmniboxQuery, Duration::from_micros(3), on_main);
                    }
                });
                while stats.count() == 0 {
                    std::thread::yield_now();
                }
                let mut wrong = 0;
                for _ in 0..100_000 {
                    let (all, work) = stats.read();
                    let label = Span::OmniboxQuery.thread_label(all.count, &work);
                    let counted = work.main_count + work.background_count >= all.count;
                    wrong += u32::from(!counted || (all.count > 0 && label != thread));
                }
                stop.store(true, Relaxed);
                assert_eq!(wrong, 0, "{thread}");
            });
        }
    }
}
