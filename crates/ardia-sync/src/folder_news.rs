use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Weak};
use std::time::{Instant, SystemTime};

use parking_lot::{Condvar, Mutex, MutexGuard};

use crate::SyncEngine;
use crate::vault::{Held, held};
use crate::vault_parallel::{Changed, MOST_CHANGED, NextStep, Schedule};

#[derive(PartialEq, Eq)]
struct Look {
    folder: bool,
    length: u64,
    modified: Option<SystemTime>,
    held: Held,
}

impl Look {
    fn at(path: &Path) -> Option<Look> {
        let found = std::fs::symlink_metadata(path).ok()?;
        Some(Look {
            folder: found.is_dir(),
            length: found.len(),
            modified: found.modified().ok(),
            held: held(path, &found),
        })
    }
}

#[derive(Default)]
struct FolderNews {
    seen: HashMap<String, Option<Look>>,
}

impl FolderNews {
    fn take_in(&mut self, changed: Changed) -> bool {
        let mut news = changed.unnamed;
        for path in changed.paths {
            let look = Look::at(Path::new(&path));
            if self.seen.get(&path).is_some_and(|known| *known == look) {
                continue;
            }
            if self.seen.len() >= MOST_CHANGED {
                self.seen.clear();
            }
            self.seen.insert(path, look);
            news = true;
        }
        news
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Next {
    Cycle,
    LookAgain,
    Wait(Option<Instant>),
}

fn next(schedule: &mut MutexGuard<'_, Schedule>, news: &mut FolderNews, now: Instant) -> Next {
    match schedule.next_step(now) {
        NextStep::Cycle => Next::Cycle,
        NextStep::Wait(until) => Next::Wait(until),
        NextStep::LookAtFolder(changed) => {
            if MutexGuard::unlocked(schedule, || news.take_in(changed)) {
                ardia_telemetry::counts::count("sync_folder_watch_wakeups");
                schedule.due = Some(now);
            }
            Next::LookAgain
        }
    }
}

fn rest(schedule: &mut MutexGuard<'_, Schedule>, wake: &Condvar, until: Option<Instant>) {
    #[cfg(any(test, feature = "test-hooks"))]
    if schedule.watched.clock.is_some() {
        schedule.watched.rests_until = Some(until);
        wake.notify_all();
        wake.wait(schedule);
        schedule.watched.rests_until = None;
        return;
    }
    match until {
        Some(until) => {
            wake.wait_until(schedule, until);
        }
        None => wake.wait(schedule),
    }
}

#[cfg(any(test, feature = "test-hooks"))]
#[derive(Default)]
pub(crate) struct Watched {
    pub(crate) clock: Option<Instant>,
    pub(crate) cycles: u64,
    rests_until: Option<Option<Instant>>,
}

#[cfg(any(test, feature = "test-hooks"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resting {
    pub cycles: u64,
    pub wakes_in: Option<std::time::Duration>,
}

#[cfg(any(test, feature = "test-hooks"))]
impl SyncEngine {
    pub fn hold_the_clock(&self) {
        self.schedule.lock().watched.clock = Some(Instant::now());
        self.wake.notify_all();
    }

    pub fn move_the_clock(&self, by: std::time::Duration) {
        let mut schedule = self.schedule.lock();
        let held = schedule.watched.clock.expect("the clock is held");
        schedule.watched.clock = Some(held + by);
        schedule.watched.rests_until = None;
        self.wake.notify_all();
    }

    pub fn once_the_loop_rests(&self) -> Resting {
        let give_up = Instant::now() + std::time::Duration::from_secs(60);
        let mut schedule = self.schedule.lock();
        let held = schedule.watched.clock.expect("the clock is held");
        schedule.watched.rests_until = None;
        self.wake.notify_all();
        loop {
            if let Some(until) = schedule.watched.rests_until {
                return Resting {
                    cycles: schedule.watched.cycles,
                    wakes_in: until.map(|until| until.saturating_duration_since(held)),
                };
            }
            let late = self.wake.wait_until(&mut schedule, give_up).timed_out();
            assert!(!late, "the sync loop never rests");
        }
    }
}

pub(crate) fn run_loop(
    engine: Weak<SyncEngine>,
    schedule_lock: Arc<Mutex<Schedule>>,
    wake: Arc<Condvar>,
) {
    let mut news = FolderNews::default();
    loop {
        let (me, job, changed) = {
            let mut schedule = schedule_lock.lock();
            loop {
                if schedule.stop {
                    drop(schedule);
                    if let Some(me) = engine.upgrade() {
                        me.save_edits_as_the_loop_ends();
                    }
                    return;
                }
                if schedule.running {
                    wake.wait(&mut schedule);
                    continue;
                }
                let now = schedule.now();
                match next(&mut schedule, &mut news, now) {
                    Next::Cycle => break,
                    Next::LookAgain => {}
                    Next::Wait(until) => rest(&mut schedule, &wake, until),
                }
            }
            let Some(me) = engine.upgrade() else {
                return;
            };
            let (force, changed) = schedule.begin_run();
            (me, force, changed)
        };
        news.take_in(changed);
        ardia_platform::scheduling::drained(|| me.cycle(false, job));
        let mut schedule = schedule_lock.lock();
        let enabled = me.inner.try_lock().is_none_or(|i| i.doc.lock().enabled);
        let now = schedule.now();
        schedule.finish_run(enabled, now, true);
        wake.notify_all();
        drop(schedule);
        drop(me);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use super::*;

    const TICK: Duration = Duration::from_millis(crate::FOLDER_WATCH_DEBOUNCE_MS);

    struct Mac {
        schedule: Mutex<Schedule>,
        news: FolderNews,
        now: Instant,
        reported: Vec<String>,
    }

    fn use_without_changing(file: &Path, at: SystemTime) {
        if let Ok(open) = fs::File::options().write(true).open(file) {
            open.set_times(fs::FileTimes::new().set_accessed(at))
                .unwrap();
        }
    }

    fn at_the_same_moment(files: [&Path; 2]) {
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let times = fs::FileTimes::new().set_modified(at);
        #[cfg(windows)]
        let times = std::os::windows::fs::FileTimesExt::set_created(times, at);
        for file in files {
            let open = fs::File::options().write(true).open(file).unwrap();
            open.set_times(times).unwrap();
        }
    }

    impl Mac {
        fn cycles_after_a_report(&mut self, file: &Path) -> usize {
            let mut cycles = 0;
            let mut schedule = self.schedule.lock();
            schedule.due = Some(self.now + Duration::from_secs(3600));
            schedule.note_folder_changed(self.now, &self.reported);
            for tick in 0..100 {
                self.now += TICK;
                if next(&mut schedule, &mut self.news, self.now) != Next::Cycle {
                    continue;
                }
                cycles += 1;
                let (_, changed) = schedule.begin_run();
                self.news.take_in(changed);
                use_without_changing(file, SystemTime::now() + Duration::from_secs(tick));
                schedule.note_folder_changed(self.now, &self.reported);
                schedule.finish_run(true, self.now, true);
            }
            cycles
        }
    }

    #[test]
    fn a_cycle_that_only_touches_metadata_never_starts_the_next_one() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("waiting.nns");
        fs::write(&file, b"one").unwrap();
        let mut mac = Mac {
            schedule: Mutex::default(),
            news: FolderNews::default(),
            now: Instant::now(),
            reported: vec![file.to_string_lossy().into_owned()],
        };
        assert_eq!(mac.cycles_after_a_report(&file), 1, "a new file");
        use_without_changing(&file, SystemTime::now() + Duration::from_secs(500));
        assert_eq!(mac.cycles_after_a_report(&file), 0, "a metadata touch");
        let other = folder.path().join("other");
        fs::write(&file, b"three").unwrap();
        fs::write(&other, b"seven").unwrap();
        at_the_same_moment([&file, &other]);
        assert_eq!(mac.cycles_after_a_report(&file), 1, "new content");
        fs::rename(&other, &file).unwrap();
        assert_eq!(mac.cycles_after_a_report(&file), 1, "a replaced file");
        fs::remove_file(&file).unwrap();
        assert_eq!(mac.cycles_after_a_report(&file), 1, "a removed file");
        assert_eq!(mac.cycles_after_a_report(&file), 0, "still removed");
    }

    #[test]
    fn what_was_seen_stays_bounded_and_a_file_seen_before_a_cycle_is_no_news_after_it() {
        let folder = tempfile::tempdir().unwrap();
        let mut news = FolderNews::default();
        let named = |range: std::ops::Range<usize>| {
            let mut changed = Changed::default();
            changed.add(
                &range
                    .map(|n| folder.path().join(n.to_string()).display().to_string())
                    .collect::<Vec<_>>(),
            );
            changed
        };
        for part in 0..5 {
            assert!(news.take_in(named(part * 5_000..(part + 1) * 5_000)));
            assert!(news.seen.len() <= MOST_CHANGED);
        }
        assert!(!news.take_in(named(24_990..25_000)));
        let flood = named(0..MOST_CHANGED + 1);
        assert!(flood.unnamed && flood.paths.is_empty());
        assert!(news.take_in(flood), "a report that names nothing counts");
    }
}
