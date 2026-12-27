use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use ardia_platform::process::ExitWatch;

use crate::epoch::EngineEpoch;
use crate::teardown::{DyingTree, PATIENCE, TeardownError, end};

#[cfg_attr(unix, path = "process/unix.rs")]
#[cfg_attr(windows, path = "process/windows.rs")]
mod platform;

pub use platform::{engine_side_channel, handles};

pub const EPOCH_ENV: &str = "ARDIA_ENGINE_EPOCH";
pub const COMMAND_BUFFER_BYTES: usize = 16 * 1024;
const EXIT_POLL: Duration = Duration::from_millis(2);

#[derive(Clone, Debug)]
pub struct EngineLaunch {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub envs: Vec<(OsString, OsString)>,
}

impl EngineLaunch {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            envs: Vec::new(),
        }
    }
}

pub struct EngineChannel {
    pub reader: Box<dyn Read + Send>,
    pub writer: Box<dyn Write + Send>,
}

fn unpark_this_thread_on_exit(watch: ExitWatch, exited: Arc<AtomicBool>) -> io::Result<()> {
    let supervisor = thread::current();
    thread::Builder::new()
        .name("ardia-engine-exit".into())
        .spawn(move || {
            if let Err(error) = watch.wait() {
                log::warn!("engine ipc: replacing an engine whose exit can't be watched: {error}");
            }
            exited.store(true, Ordering::Release);
            supervisor.unpark();
        })?;
    Ok(())
}

pub struct EngineProcess {
    child: Child,
    exited: Arc<AtomicBool>,
    reaped: bool,
    patience_in_drop: Duration,
    gone: bool,
    tree: platform::Tree,
}

impl EngineProcess {
    pub fn spawn(
        launch: &EngineLaunch,
        epoch: EngineEpoch,
    ) -> io::Result<(EngineProcess, EngineChannel)> {
        let mut command = Command::new(&launch.program);
        command
            .args(&launch.args)
            .envs(launch.envs.iter().map(|(key, value)| (key, value)))
            .env(EPOCH_ENV, epoch.get().to_string())
            .stderr(Stdio::inherit());
        let (child, tree, channel) = platform::spawn(command)?;
        let exited = Arc::new(AtomicBool::new(false));
        let process = EngineProcess {
            child,
            exited: Arc::clone(&exited),
            reaped: false,
            patience_in_drop: PATIENCE,
            gone: false,
            tree,
        };
        unpark_this_thread_on_exit(ExitWatch::of(&process.child)?, exited)?;
        Ok((process, channel))
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    pub fn has_exited(&self) -> bool {
        self.reaped || self.exited.load(Ordering::Acquire)
    }

    pub fn kill_tree(&mut self) -> Result<(), TeardownError> {
        self.kill_tree_within(PATIENCE)
    }

    pub(crate) fn kill_tree_within(&mut self, patience: Duration) -> Result<(), TeardownError> {
        if self.gone {
            return Ok(());
        }
        self.patience_in_drop = Duration::ZERO;
        let ended = end(&mut Attempt {
            process: self,
            deadline: Instant::now() + patience,
        });
        self.gone = ended.is_ok();
        ended
    }
}

struct Attempt<'a> {
    process: &'a mut EngineProcess,
    deadline: Instant,
}

impl DyingTree for Attempt<'_> {
    fn signal(&mut self) -> io::Result<()> {
        let process = &mut *self.process;
        process.tree.signal(&mut process.child, process.reaped)
    }

    fn leader_is_reaped(&mut self) -> io::Result<bool> {
        if !self.process.reaped {
            let status = self.process.child.try_wait();
            self.process.reaped = !matches!(status, Ok(None));
            status?;
        }
        Ok(self.process.reaped)
    }

    fn is_empty(&mut self) -> io::Result<bool> {
        self.process.tree.is_empty(&self.process.child)
    }

    fn wait_a_moment(&mut self) -> bool {
        let left = self.deadline.saturating_duration_since(Instant::now());
        thread::park_timeout(EXIT_POLL.min(left));
        !left.is_zero()
    }
}

impl Drop for EngineProcess {
    fn drop(&mut self) {
        if let Err(error) = self.kill_tree_within(self.patience_in_drop) {
            log::warn!(
                "engine ipc: tearing down engine process {} failed: {error}",
                self.child.id()
            );
        }
    }
}
