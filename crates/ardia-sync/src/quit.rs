use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::commits::{Live, Step};
use crate::store::CommitError;
use crate::{Clock, Inner, QUIT_WAIT, SyncEngine, note_session_writes};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    AnotherFollows,
    Last,
}

impl SyncEngine {
    pub fn shutdown(&self) -> bool {
        self.shutdown_within(QUIT_WAIT)
    }

    pub fn shutdown_within(&self, wait: Duration) -> bool {
        self.shutdown_by(Instant::now() + wait).succeeded
    }

    pub fn shutdown_by(&self, deadline: Instant) -> ardia_state::settled::Settled {
        self.stop_by(Stop::Last, deadline)
    }

    pub fn stop_by(&self, stop: Stop, deadline: Instant) -> ardia_state::settled::Settled {
        self.folder_patience.quit_by(deadline);
        self.quitting.store(true, Ordering::Release);
        let mut settled = true;
        let mut committed = true;
        {
            let mut schedule = self.schedule.lock();
            schedule.stop = true;
            self.wake.notify_all();
            while schedule.running && Instant::now() < deadline {
                self.wake.wait_until(&mut schedule, deadline);
            }
            settled &= !schedule.running;
        }
        while (self.setting_edits_underway() || self.stopping.load(Ordering::Acquire))
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        settled &= self.setting_edits_ended() && !self.stopping.load(Ordering::Acquire);
        let inner = self
            .inner
            .try_lock_for(deadline.saturating_duration_since(Instant::now()));
        let inner_taken = inner.is_some();
        if let Some(mut inner) = inner {
            let Inner {
                doc,
                scopes,
                writer,
                clock,
                ..
            } = &mut *inner;
            note_session_writes(&mut doc.lock(), scopes, writer);
            let step = Step {
                deltas: scopes.keys().cloned().collect(),
                clock: clock.as_ref().map(Clock::last),
                ..Step::default()
            };
            let saved = writer.commit(doc, scopes, Live::None, step);
            let mut saved_before = self.saved_at_quit.lock();
            match saved {
                Ok(_) => *saved_before = settled.then(|| doc.lock().clone()),
                Err(CommitError::Closed) if saved_before.as_ref() == Some(&*doc.lock()) => {}
                Err(problem) => {
                    log::warn!("[sync] couldn't save sync's state at quit: {problem}");
                    committed = false;
                }
            }
        }
        settled &= inner_taken;
        let tried_again = stop == Stop::AnotherFollows && !(settled && committed);
        if let Some(store) = self.store_in_use().filter(|_| !tried_again) {
            match store.try_lock_for(deadline.saturating_duration_since(Instant::now())) {
                Some(mut store) => store.close(),
                None => {
                    log::warn!("[sync] sync's state was busy at quit, so it wasn't closed");
                    settled = false;
                }
            }
        }
        ardia_state::settled::Settled::of(settled, committed)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ardia_state::settled::Settled;

    use crate::crash_tests::FaultFs;
    use crate::tests::{Mac, mac_with_fs, open_engine, tmp};

    use super::*;

    const GIVE_UP: Duration = Duration::from_secs(60);

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Between {
        Nothing,
        AChange,
    }

    fn change(m: &Mac, history: bool) {
        let mut doc = m.engine.doc.lock();
        doc.types.insert("history".into(), history);
    }

    fn stop(m: &Mac) -> Settled {
        m.engine.shutdown_by(Instant::now() + GIVE_UP)
    }

    #[test]
    fn a_later_stop_reports_a_failed_save_only_if_one_failed_or_was_missed() {
        for sync_on in [false, true] {
            for disk_fails in [false, true] {
                for between in [Between::Nothing, Between::AChange] {
                    let case = format!("sync {sync_on}, disk fails {disk_fails}, {between:?}");
                    let (folder, disk) = (tmp(), Arc::new(FaultFs::default()));
                    let m = mac_with_fs("Quits", disk.clone());
                    if sync_on {
                        m.turn_on_dir(folder.path());
                        m.cycles(1);
                    }
                    change(&m, false);
                    disk.fail(disk_fails);
                    let first = stop(&m);
                    disk.fail(false);
                    assert_eq!(first, Settled::of(true, !disk_fails), "{case}");
                    if between == Between::AChange {
                        change(&m, true);
                    }
                    let nothing_missed = !disk_fails && between == Between::Nothing;
                    for _ in 0..2 {
                        assert_eq!(stop(&m), Settled::of(true, nothing_missed), "{case}");
                    }
                }
            }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Goes {
        Well,
        DiskFails,
        NoTime,
    }

    fn stop_as(m: &Mac, disk: &FaultFs, stop: Stop, goes: Goes) -> Settled {
        let busy = (goes == Goes::NoTime).then(|| m.engine.inner.lock());
        disk.fail(goes == Goes::DiskFails);
        let wait = if goes == Goes::NoTime {
            Duration::ZERO
        } else {
            GIVE_UP
        };
        let stopped = m.engine.stop_by(stop, Instant::now() + wait);
        disk.fail(false);
        drop(busy);
        stopped
    }

    #[test]
    fn the_last_stop_saves_what_an_earlier_one_could_not_and_always_closes() {
        for sync_on in [false, true] {
            for first in [Goes::Well, Goes::DiskFails, Goes::NoTime] {
                for last in [Goes::Well, Goes::DiskFails] {
                    let case = format!("sync {sync_on}, first {first:?}, last {last:?}");
                    let (folder, disk) = (tmp(), Arc::new(FaultFs::default()));
                    let m = mac_with_fs("Quits", disk.clone());
                    if sync_on {
                        m.turn_on_dir(folder.path());
                        m.cycles(1);
                    }
                    change(&m, false);
                    let store = m.engine.store_in_use().expect("sync's store");

                    let stopped = stop_as(&m, &disk, Stop::AnotherFollows, first);
                    let done = stopped.finished && stopped.succeeded;
                    assert_eq!(done, first == Goes::Well, "{case}");
                    assert_eq!(store.lock().closed(), done, "{case}");

                    let saved = done || last == Goes::Well;
                    let stopped = stop_as(&m, &disk, Stop::Last, last);
                    assert_eq!(stopped, Settled::of(true, saved), "{case}");
                    assert!(store.lock().closed(), "{case}");

                    let next = open_engine(m.data.path(), m.store.clone(), "Next");
                    let history = next.doc.lock().types.get("history").copied();
                    assert_eq!(history == Some(false), saved, "{case}: {history:?}");
                    assert_eq!(next.shutdown_by(Instant::now() + GIVE_UP), Settled::DONE);
                }
            }
        }
    }

    #[test]
    fn a_stop_after_one_that_ran_out_of_time_still_reports_the_missed_save() {
        let m = mac_with_fs("Quits", Arc::new(FaultFs::default()));
        change(&m, false);
        let busy = m.engine.inner.lock();
        assert!(!m.engine.shutdown_by(Instant::now()).finished);
        drop(busy);
        assert_eq!(stop(&m), Settled::of(true, false));
    }
}
