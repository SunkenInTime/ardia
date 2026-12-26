use std::path::Path;
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Instant;

use ardia_state::settled::Settled;

#[derive(Default)]
struct Turns {
    asked: u64,
    running: usize,
    refused: bool,
}

#[derive(Default)]
pub(super) struct Saves {
    turns: Mutex<Turns>,
    writing: Mutex<()>,
    ended: Condvar,
}

pub(super) struct Save {
    saves: &'static Saves,
    turn: u64,
    saved: bool,
}

impl Saves {
    pub(super) const fn new() -> Self {
        Self {
            turns: Mutex::new(Turns {
                asked: 0,
                running: 0,
                refused: false,
            }),
            writing: Mutex::new(()),
            ended: Condvar::new(),
        }
    }

    pub(super) fn begin(&'static self) -> Save {
        let mut turns = self.turns.lock().unwrap_or_else(PoisonError::into_inner);
        turns.asked += 1;
        turns.running += 1;
        Save {
            saves: self,
            turn: turns.asked,
            saved: false,
        }
    }

    pub(super) fn settle_by(&self, deadline: Instant) -> Settled {
        let mut turns = self.turns.lock().unwrap_or_else(PoisonError::into_inner);
        while turns.running > 0 {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Settled::RUNNING;
            }
            turns = self
                .ended
                .wait_timeout(turns, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        Settled::of(true, !turns.refused)
    }

    fn is_newest(&self, turn: u64) -> bool {
        let turns = self.turns.lock().unwrap_or_else(PoisonError::into_inner);
        turns.asked == turn
    }
}

impl Save {
    pub(super) fn write(mut self, path: &Path, data: &[u8]) {
        let saves = self.saves;
        let _writing = saves.writing.lock().unwrap_or_else(PoisonError::into_inner);
        if !saves.is_newest(self.turn) {
            return;
        }
        let partial = path.with_extension("partial");
        self.saved =
            std::fs::write(&partial, data).is_ok() && std::fs::rename(&partial, path).is_ok();
        if !self.saved {
            let _ = std::fs::remove_file(&partial);
        }
    }
}

impl Drop for Save {
    fn drop(&mut self) {
        let mut turns = self
            .saves
            .turns
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        turns.running -= 1;
        if turns.asked == self.turn {
            turns.refused = !self.saved;
        }
        self.saves.ended.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn saves() -> &'static Saves {
        Box::leak(Box::default())
    }

    #[test]
    fn a_quit_waits_for_a_save_and_the_newest_one_wins() {
        let saves = saves();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blocker.json");
        assert_eq!(saves.settle_by(Instant::now()), Settled::DONE);
        let (older, newer) = (saves.begin(), saves.begin());
        assert_eq!(saves.settle_by(Instant::now()), Settled::RUNNING);
        newer.write(&path, b"newer");
        assert_eq!(saves.settle_by(Instant::now()), Settled::RUNNING);
        let late = path.clone();
        let writer = std::thread::spawn(move || older.write(&late, b"older"));
        let settled = saves.settle_by(Instant::now() + Duration::from_secs(60));
        writer.join().unwrap();
        assert_eq!(settled, Settled::DONE);
        assert_eq!(std::fs::read(&path).unwrap(), b"newer");
    }

    #[test]
    fn a_save_that_never_ran_or_could_not_be_written_is_told() {
        let saves = saves();
        let dir = tempfile::tempdir().unwrap();
        drop(saves.begin());
        assert_eq!(saves.settle_by(Instant::now()), Settled::FAILED);
        saves.begin().write(&dir.path().join("a.json"), b"{}");
        assert_eq!(saves.settle_by(Instant::now()), Settled::DONE);
        saves
            .begin()
            .write(&dir.path().join("gone").join("a.json"), b"{}");
        assert_eq!(saves.settle_by(Instant::now()), Settled::FAILED);
    }
}
