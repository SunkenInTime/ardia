use std::fmt;
use std::io;
use std::thread;
use std::time::Duration;

use crate::process::EngineProcess;

#[cfg(test)]
pub(crate) mod tests;

pub(crate) const PATIENCE: Duration = Duration::from_secs(5);
const RETRY_EVERY: Duration = Duration::from_millis(250);

pub(crate) type KillTree =
    Box<dyn FnMut(&mut EngineProcess, Duration) -> Result<(), TeardownError> + Send>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeardownError {
    KillRefused(io::ErrorKind),
    StillRunning,
    Unverifiable(io::ErrorKind),
    SupervisorPanicked,
}

impl fmt::Display for TeardownError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KillRefused(kind) => write!(f, "the engine's processes can't be ended: {kind}"),
            Self::StillRunning => write!(f, "a killed engine process is still running"),
            Self::Unverifiable(kind) => write!(f, "the engine's exit can't be checked: {kind}"),
            Self::SupervisorPanicked => write!(f, "the engine's supervisor thread panicked"),
        }
    }
}

impl std::error::Error for TeardownError {}

#[derive(Default)]
pub struct Teardown {
    error: Option<TeardownError>,
    process: Option<EngineProcess>,
}

impl Teardown {
    pub(crate) fn new(error: Option<TeardownError>, process: Option<EngineProcess>) -> Self {
        Self { error, process }
    }

    pub(crate) fn of(process: EngineProcess, kill: &mut KillTree) -> Self {
        let mut teardown = Self::new(None, Some(process));
        teardown.attempt(kill, PATIENCE);
        teardown
    }

    pub fn outcome(&self) -> Result<(), TeardownError> {
        self.error.map_or(Ok(()), Err)
    }

    pub(crate) fn attempt(&mut self, kill: &mut KillTree, patience: Duration) {
        if let Some(mut process) = self.process.take() {
            self.error = kill(&mut process, patience).err();
            self.process = self.error.map(|_| process);
        }
    }

    pub(crate) fn wait_until_gone(
        mut self,
        mut kill: KillTree,
        wanted: impl Fn() -> bool,
    ) -> Result<(), TeardownError> {
        self.attempt(&mut kill, Duration::ZERO);
        while self.process.is_some() && wanted() {
            thread::sleep(RETRY_EVERY);
            self.attempt(&mut kill, Duration::ZERO);
        }
        self.outcome()
    }
}

pub(crate) trait DyingTree {
    fn signal(&mut self) -> io::Result<()>;
    fn leader_is_reaped(&mut self) -> io::Result<bool>;
    fn is_empty(&mut self) -> io::Result<bool>;
    fn wait_a_moment(&mut self) -> bool;
}

pub(crate) fn end(tree: &mut impl DyingTree) -> Result<(), TeardownError> {
    let unverifiable = |error: io::Error| TeardownError::Unverifiable(error.kind());
    let unfinished = match tree.signal() {
        Ok(()) => TeardownError::StillRunning,
        Err(error) => TeardownError::KillRefused(error.kind()),
    };
    while !(tree.leader_is_reaped().map_err(unverifiable)?
        && tree.is_empty().map_err(unverifiable)?)
    {
        if !tree.wait_a_moment() {
            return Err(unfinished);
        }
    }
    Ok(())
}
