use std::io::{ErrorKind, Read, Result};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStderr, ChildStdout, Command, ExitStatus, Output, Stdio};
use std::time::Duration;

const READ_AT_ONCE: usize = 1 << 20;
const PAUSE: Duration = Duration::from_millis(20);

pub(crate) struct Keeps {
    pub(crate) stdout: Option<usize>,
    pub(crate) stderr: Option<usize>,
    pub(crate) stops_children: bool,
}

struct Kept<P> {
    pipe: Option<P>,
    kept: Vec<u8>,
    limit: usize,
}

impl<P: Read + AsRawFd> Kept<P> {
    fn new(pipe: Option<P>, limit: Option<usize>) -> Self {
        Self {
            pipe: pipe.filter(never_waits),
            kept: Vec::new(),
            limit: limit.unwrap_or(0),
        }
    }

    fn take_ready(&mut self) {
        let Some(pipe) = &mut self.pipe else {
            return;
        };
        let mut buffer = [0; 4096];
        for _ in 0..READ_AT_ONCE / buffer.len() {
            match pipe.read(&mut buffer) {
                Ok(0) => return,
                Ok(read) => {
                    let room = self.limit - self.kept.len();
                    self.kept.extend_from_slice(&buffer[..read.min(room)]);
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(_) => return,
            }
        }
    }
}

trait Helper {
    fn ended(&mut self) -> Result<Option<ExitStatus>>;
    fn take_ready(&mut self);
    fn stop(&mut self) -> bool;
}

struct Started {
    child: Child,
    stdout: Kept<ChildStdout>,
    stderr: Kept<ChildStderr>,
    stops_children: bool,
}

impl Helper for Started {
    fn ended(&mut self) -> Result<Option<ExitStatus>> {
        self.child.try_wait()
    }

    fn take_ready(&mut self) {
        self.stdout.take_ready();
        self.stderr.take_ready();
    }

    fn stop(&mut self) -> bool {
        let stopped = if self.stops_children {
            unsafe { libc::killpg(self.child.id() as libc::pid_t, libc::SIGKILL) == 0 }
        } else {
            self.child.kill().is_ok()
        };
        if stopped {
            let _ = self.child.wait();
        }
        stopped
    }
}

fn follow(
    helper: &mut impl Helper,
    mut expired: impl FnMut() -> bool,
    mut pause: impl FnMut(),
) -> Result<Option<ExitStatus>> {
    let mut may_stop = true;
    loop {
        let ended = helper.ended();
        helper.take_ready();
        match ended {
            Ok(Some(status)) => return Ok(Some(status)),
            Ok(None) if !may_stop || !expired() => pause(),
            _ if helper.stop() => return Ok(None),
            Ok(None) => may_stop = false,
            Err(error) => return Err(error),
        }
    }
}

pub(crate) fn answer(
    command: &mut Command,
    keeps: Keeps,
    expired: impl FnMut() -> bool,
) -> Result<Option<Output>> {
    let piped = |limit: Option<usize>| limit.map_or_else(Stdio::null, |_| Stdio::piped());
    command
        .stdin(Stdio::null())
        .stdout(piped(keeps.stdout))
        .stderr(piped(keeps.stderr));
    if keeps.stops_children {
        command.process_group(0);
    }
    let mut child = crate::spawn::spawn(command)?;
    let mut helper = Started {
        stdout: Kept::new(child.stdout.take(), keeps.stdout),
        stderr: Kept::new(child.stderr.take(), keeps.stderr),
        stops_children: keeps.stops_children,
        child,
    };
    let status = follow(&mut helper, expired, || std::thread::sleep(PAUSE))?;
    Ok(status.map(|status| Output {
        status,
        stdout: helper.stdout.kept,
        stderr: helper.stderr.kept,
    }))
}

fn never_waits(pipe: &impl AsRawFd) -> bool {
    let fd = pipe.as_raw_fd();
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    flags >= 0 && unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } >= 0
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::os::unix::process::ExitStatusExt;

    use super::*;

    const STEPS: u32 = 14;

    struct Script<'a> {
        now: &'a Cell<u32>,
        exits: Option<u32>,
        writes: u32,
        fails: Option<u32>,
        deadline: Option<u32>,
        stoppable: bool,
        taken: bool,
        stops: u32,
    }

    fn step(now: &Cell<u32>) -> u32 {
        now.set(now.get() + 1);
        assert!(now.get() < STEPS * 4, "it never came back");
        now.get()
    }

    impl Helper for Script<'_> {
        fn ended(&mut self) -> Result<Option<ExitStatus>> {
            let now = step(self.now);
            if self.fails.is_some_and(|at| at <= now) {
                return Err(ErrorKind::Other.into());
            }
            let ended = self.exits.is_some_and(|at| at <= now);
            Ok(ended.then(|| ExitStatus::from_raw(0)))
        }

        fn take_ready(&mut self) {
            self.taken |= self.writes <= step(self.now);
        }

        fn stop(&mut self) -> bool {
            let now = step(self.now);
            let late = self.deadline.is_some_and(|at| at <= now);
            assert!(late || self.fails.is_some(), "stopped before its deadline");
            self.stops += 1;
            self.stoppable
        }
    }

    #[test]
    fn every_order_of_exit_output_deadline_and_failed_stop_ends_with_the_whole_answer() {
        let times = || (0..STEPS).map(Some).chain([None]);
        let mut seen = [0; 3];
        for (exits, deadline) in times().flat_map(|exits| times().map(move |at| (exits, at))) {
            for (fails, stoppable) in times().flat_map(|at| [(at, true), (at, false)]) {
                if exits.is_none() && fails.is_none() && (deadline.is_none() || !stoppable) {
                    continue;
                }
                for writes in 0..=exits.unwrap_or(STEPS) {
                    let now = Cell::new(0);
                    let mut helper = Script {
                        now: &now,
                        exits,
                        writes,
                        fails,
                        deadline,
                        stoppable,
                        taken: false,
                        stops: 0,
                    };
                    let expired = || deadline.is_some_and(|at| at <= step(&now));
                    let answer = follow(&mut helper, expired, || {
                        step(&now);
                    });
                    match answer {
                        Ok(Some(_)) => {
                            assert!(helper.taken, "output from before the exit is missing");
                            assert!(!stoppable || helper.stops == 0);
                            seen[0] += 1;
                        }
                        Ok(None) => {
                            assert!(stoppable && helper.stops == 1);
                            seen[1] += 1;
                        }
                        Err(_) => {
                            assert!(fails.is_some() && !stoppable);
                            seen[2] += 1;
                        }
                    }
                    assert!(helper.stops <= 1 + u32::from(fails.is_some()));
                    let last = [exits, fails].into_iter().flatten().min();
                    assert!(
                        last.is_none_or(|at| now.get() <= at + 8),
                        "it came back late"
                    );
                }
            }
        }
        assert!(seen.iter().all(|count| *count > 100), "{seen:?}");
    }
}
