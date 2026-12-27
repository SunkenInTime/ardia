use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ardia_fs::settled_times::FILE_TIME_STEP;
use ardia_state::platform::PlatformProfile;
use parking_lot::Mutex;

use super::super::official::{self, Receipt, TreeStamp};
use super::Manager;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SecondCheck {
    NotNeeded,
    Waits(u64),
    Due,
}

struct Known<S> {
    digest: String,
    stamp: S,
    intact: bool,
    began: u64,
    verified_at: Instant,
    second: SecondCheck,
}

pub(super) struct Began<S> {
    stamp: S,
    settled: bool,
    second: bool,
    order: u64,
}

struct Cache<S> {
    known: BTreeMap<String, Known<S>>,
    started: u64,
}

impl<S> Default for Cache<S> {
    fn default() -> Self {
        Self {
            known: BTreeMap::new(),
            started: 0,
        }
    }
}

const VERIFY_AGAIN_AFTER: Duration = Duration::from_secs(30);

fn is_fresh(age: Duration, stamps_show_every_change: bool) -> bool {
    stamps_show_every_change || age < VERIFY_AGAIN_AFTER
}

impl<S: PartialEq> Cache<S> {
    fn second_is_due(&self, name: &str) -> bool {
        let known = self.known.get(name);
        known.is_some_and(|known| known.second == SecondCheck::Due)
    }

    fn begin(&mut self, name: &str) -> (u64, bool) {
        self.started += 1;
        (self.started, self.second_is_due(name))
    }

    fn answer(&self, name: &str, digest: &str, stamp: &S) -> Option<bool> {
        let stamps_show_every_change = PlatformProfile::current()
            .capabilities
            .file_stamps_show_every_change();
        self.known
            .get(name)
            .filter(|known| known.digest == digest && known.stamp == *stamp)
            .filter(|known| is_fresh(known.verified_at.elapsed(), stamps_show_every_change))
            .map(|known| known.intact)
    }

    fn record(&mut self, name: &str, digest: &str, check: Began<S>, intact: bool) -> Option<u64> {
        let same = self
            .known
            .get(name)
            .filter(|known| known.digest == digest && known.stamp == check.stamp);
        if same.is_some_and(|known| known.began > check.order) {
            return None;
        }
        let second = match same.map(|known| known.second) {
            _ if check.settled => SecondCheck::NotNeeded,
            Some(_) if check.second => SecondCheck::NotNeeded,
            Some(before) => before,
            None => SecondCheck::Waits(check.order),
        };
        let starts_waiting = same.is_none() && second == SecondCheck::Waits(check.order);
        let known = Known {
            digest: digest.to_owned(),
            stamp: check.stamp,
            intact,
            began: check.order,
            verified_at: Instant::now(),
            second,
        };
        self.known.insert(name.to_owned(), known);
        starts_waiting.then_some(check.order)
    }

    fn time_is_up(&mut self, name: &str, ticket: u64) -> bool {
        let waiting = self
            .known
            .get_mut(name)
            .filter(|known| known.second == SecondCheck::Waits(ticket));
        waiting
            .map(|known| known.second = SecondCheck::Due)
            .is_some()
    }

    fn forget(&mut self, name: &str) {
        self.known.remove(name);
    }
}

#[derive(Default)]
pub(super) struct IntactChecks {
    cache: Arc<Mutex<Cache<TreeStamp>>>,
    #[cfg(test)]
    timed: AtomicBool,
}

impl Manager {
    pub(in super::super) fn invalidate_intact(&self, name: &str) {
        self.intact.cache.lock().forget(name);
    }

    pub(super) fn begin_intact_check(&self, name: &str, dir: &Path) -> Option<Began<TreeStamp>> {
        let (order, second) = self.intact.cache.lock().begin(name);
        let (stamp, settled) = official::settled_tree_stamp(dir)?;
        Some(Began {
            stamp,
            settled,
            second,
            order,
        })
    }

    pub(super) fn finish_intact_check(
        &self,
        name: &str,
        dir: &Path,
        began: Option<Began<TreeStamp>>,
        (receipt, intact): (&Receipt, bool),
    ) -> Option<TreeStamp> {
        let unchanged =
            began.filter(|began| official::tree_stamp(dir).as_ref() == Some(&began.stamp));
        let Some(began) = unchanged else {
            self.invalidate_intact(name);
            return None;
        };
        let stamp = began.stamp.clone();
        let mut cache = self.intact.cache.lock();
        let waits = cache.record(name, &receipt.digest, began, intact);
        drop(cache);
        if let Some(ticket) = waits {
            self.time_second_intact_check(name, ticket);
        }
        Some(stamp)
    }

    fn time_second_intact_check(&self, name: &str, ticket: u64) {
        #[cfg(test)]
        if !self.intact.timed.load(Ordering::Acquire) {
            return;
        }
        let (cache, name) = (Arc::clone(&self.intact.cache), name.to_owned());
        let look = self.shown.asker();
        crate::counted::schedule_under("plugin-second-check", FILE_TIME_STEP, move || {
            if cache.lock().time_is_up(&name, ticket) {
                look();
            }
        });
    }

    pub(super) fn intact_verified(&self, name: &str, receipt: &Receipt) -> bool {
        let dir = self.official_root().join(name);
        let began = self.begin_intact_check(name, &dir);
        let intact = official::intact_receipt(receipt, name, &dir);
        self.finish_intact_check(name, &dir, began, (receipt, intact));
        intact
    }

    pub(super) fn intact_cached(&self, name: &str, receipt: &Receipt) -> bool {
        let dir = self.official_root().join(name);
        let named = dir.file_name().is_some_and(|leaf| leaf == name);
        let Some(began) = named.then(|| self.begin_intact_check(name, &dir)).flatten() else {
            self.invalidate_intact(name);
            return false;
        };
        let cache = self.intact.cache.lock();
        let known = cache.answer(name, &receipt.digest, &began.stamp);
        drop(cache);
        known.unwrap_or_else(|| {
            let intact = official::intact_receipt(receipt, name, &dir);
            self.finish_intact_check(name, &dir, Some(began), (receipt, intact));
            intact
        })
    }

    pub(super) fn intact_when_looking(&self, name: &str, receipt: &Receipt) -> bool {
        let due = self.intact.cache.lock().second_is_due(name);
        if due {
            self.intact_verified(name, receipt)
        } else {
            self.intact_cached(name, receipt)
        }
    }

    #[cfg(test)]
    pub fn time_second_checks(&self) {
        self.intact.timed.store(true, Ordering::Release);
    }

    #[cfg(test)]
    pub fn end_the_wait_for_a_second_check(&self, name: &str) -> bool {
        let mut cache = self.intact.cache.lock();
        let ticket = cache.known.get(name).map(|known| known.second);
        matches!(ticket, Some(SecondCheck::Waits(ticket)) if cache.time_is_up(name, ticket))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KIT: &str = "kit";
    const DIGEST: &str = "digest";
    const LIMIT: u64 = 2;
    const LENGTH: u32 = 6;

    #[derive(Clone, Copy, Debug)]
    enum Step {
        Damage,
        Repair,
        Tick,
        WaitForTheLimit,
        Look,
        SlowCheckReads,
        SlowCheckEnds,
        Forget,
    }

    const STEPS: [Step; 8] = [
        Step::Damage,
        Step::Repair,
        Step::Tick,
        Step::WaitForTheLimit,
        Step::Look,
        Step::SlowCheckReads,
        Step::SlowCheckEnds,
        Step::Forget,
    ];

    #[derive(Default)]
    struct Model {
        cache: Cache<u64>,
        now: u64,
        changed_at: u64,
        damaged: bool,
        slow: Option<(Began<u64>, bool)>,
        timers: Vec<(u64, u64)>,
        reads: usize,
    }

    impl Model {
        fn read(&mut self) -> (Began<u64>, bool) {
            self.reads += 1;
            let (order, second) = self.cache.begin(KIT);
            let began = Began {
                stamp: self.changed_at,
                settled: self.now >= self.changed_at + LIMIT,
                second,
                order,
            };
            (began, !self.damaged)
        }

        fn end(&mut self, (began, intact): (Began<u64>, bool)) {
            if began.stamp != self.changed_at {
                self.cache.forget(KIT);
            } else if let Some(ticket) = self.cache.record(KIT, DIGEST, began, intact) {
                self.timers.push((self.now + LIMIT, ticket));
            }
        }

        fn pass(&mut self, ticks: u64) {
            self.now += ticks;
            let now = self.now;
            for (_, ticket) in self.timers.extract_if(.., |(at, _)| *at <= now) {
                self.cache.time_is_up(KIT, ticket);
            }
        }

        fn answer(&self) -> Option<bool> {
            self.cache.answer(KIT, DIGEST, &self.changed_at)
        }

        fn take(&mut self, step: Step) {
            match step {
                Step::Damage | Step::Repair => {
                    self.damaged = matches!(step, Step::Damage);
                    self.changed_at = self.now;
                }
                Step::Tick => self.pass(1),
                Step::WaitForTheLimit => self.pass(LIMIT),
                Step::Look => {
                    if self.cache.second_is_due(KIT) || self.answer().is_none() {
                        let read = self.read();
                        self.end(read);
                    }
                }
                Step::SlowCheckReads => {
                    if self.slow.is_none() {
                        self.slow = Some(self.read());
                    }
                }
                Step::SlowCheckEnds => {
                    if let Some(slow) = self.slow.take() {
                        self.end(slow);
                    }
                }
                Step::Forget => self.cache.forget(KIT),
            }
        }
    }

    #[test]
    fn no_order_of_changes_and_checks_keeps_a_wrong_answer_or_checks_forever() {
        for order in 0..STEPS.len().pow(LENGTH) {
            let steps: Vec<Step> = (0..LENGTH)
                .map(|at| STEPS[order / STEPS.len().pow(at) % STEPS.len()])
                .collect();
            let mut model = Model::default();
            for step in &steps {
                model.take(*step);
            }
            for step in [
                Step::SlowCheckEnds,
                Step::Look,
                Step::WaitForTheLimit,
                Step::Look,
            ] {
                model.take(step);
            }
            assert_eq!(model.answer(), Some(!model.damaged), "{steps:?}");
            let reads = model.reads;
            for _ in 0..3 {
                model.take(Step::WaitForTheLimit);
                model.take(Step::Look);
            }
            assert_eq!(model.reads, reads, "{steps:?} keeps checking");
        }
    }

    #[test]
    fn a_check_expires_only_where_stamps_can_miss_a_change() {
        let just_before = VERIFY_AGAIN_AFTER - Duration::from_nanos(1);
        for (age, stamps_show_every_change, fresh) in [
            (just_before, false, true),
            (VERIFY_AGAIN_AFTER, false, false),
            (VERIFY_AGAIN_AFTER * 100, true, true),
        ] {
            assert_eq!(is_fresh(age, stamps_show_every_change), fresh, "{age:?}");
        }
    }

    #[test]
    fn files_from_the_future_are_checked_twice_and_no_more() {
        let mut model = Model {
            changed_at: 1_000,
            ..Model::default()
        };
        for _ in 0..5 {
            model.take(Step::Look);
            model.take(Step::WaitForTheLimit);
        }
        assert_eq!((model.reads, model.answer()), (2, Some(true)));
    }
}
