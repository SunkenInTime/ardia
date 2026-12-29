use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use crate::turns::Turn;

pub type Write = Box<dyn Fn() -> io::Result<()> + Send>;
type Job = Box<dyn FnOnce() + Send>;

#[derive(Default)]
pub struct Saves {
    progress: Mutex<Progress>,
    changed: Condvar,
}

#[derive(Default)]
struct Progress {
    running: usize,
    refused: BTreeMap<&'static str, (Turn, Write)>,
}

pub struct Saving(Arc<Saves>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    Saved,
    Refused,
    StillSaving,
}

impl Saves {
    pub fn begin(self: &Arc<Self>) -> Saving {
        self.progress().running += 1;
        Saving(self.clone())
    }

    pub fn settle_by(
        self: &Arc<Self>,
        deadline: Instant,
        start: impl FnOnce(Job) -> io::Result<()>,
    ) -> Ended {
        if !self.idle_by(deadline) {
            return Ended::StillSaving;
        }
        let refused = std::mem::take(&mut self.progress().refused);
        if refused.is_empty() {
            return Ended::Saved;
        }
        let saving = self.begin();
        let again = move || {
            for (file, (turn, write)) in refused {
                saving.write(file, turn, write);
            }
        };
        if start(Box::new(again)).is_err() {
            return Ended::Refused;
        }
        match self.idle_by(deadline) {
            false => Ended::StillSaving,
            true if self.progress().refused.is_empty() => Ended::Saved,
            true => Ended::Refused,
        }
    }

    fn progress(&self) -> MutexGuard<'_, Progress> {
        self.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn idle_by(&self, deadline: Instant) -> bool {
        let left = deadline.saturating_duration_since(Instant::now());
        self.changed
            .wait_timeout_while(self.progress(), left, |progress| progress.running > 0)
            .unwrap_or_else(PoisonError::into_inner)
            .0
            .running
            == 0
    }
}

impl Saving {
    pub fn run(self, file: &'static str, turn: Turn, write: Write) {
        self.write(file, turn, write);
    }

    pub fn run_once(self, file: &'static str, turn: Turn, write: Write) {
        turn.run(|| {
            self.0.progress().refused.remove(file);
            let _ = write();
        });
    }

    fn write(&self, file: &'static str, turn: Turn, write: Write) {
        let same = turn.clone();
        turn.run(|| {
            let made = write();
            let mut progress = self.0.progress();
            progress.refused.remove(file);
            if made.is_err() {
                progress.refused.insert(file, (same, write));
            }
        });
    }
}

impl Drop for Saving {
    fn drop(&mut self) {
        self.0.progress().running -= 1;
        self.0.changed.notify_all();
    }
}

#[cfg(test)]
#[path = "saves/tests.rs"]
mod tests;
