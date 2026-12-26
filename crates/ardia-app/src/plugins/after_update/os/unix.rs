use crate::platform::process_group::members;
use std::io::{Error, ErrorKind, Result};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command};

pub const STOP_IS_GRACEFUL: bool = true;

pub fn prepare(command: &mut Command) {
    command.process_group(0);
}

pub fn prepare_with_low_priority(command: &mut Command) {
    prepare(command);
}

pub struct Group {
    leader: i32,
}

impl Group {
    pub fn adopt(mut child: Child) -> Result<(Child, Group)> {
        match i32::try_from(child.id()) {
            Ok(leader) => Ok((child, Group { leader })),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(ErrorKind::InvalidData.into())
            }
        }
    }

    pub fn start(&self) -> Result<()> {
        Ok(())
    }

    pub fn id(&self) -> u32 {
        self.leader.unsigned_abs()
    }

    pub fn stop(&self, hard: bool) {
        let signal = if hard { libc::SIGKILL } else { libc::SIGTERM };
        unsafe {
            libc::kill(-self.leader, signal);
        }
    }

    pub fn leader_exited(&self) -> bool {
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let waited = retry_interrupted(|| {
            let got = unsafe {
                libc::waitid(
                    libc::P_PID,
                    self.leader as libc::id_t,
                    &mut info,
                    libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                )
            };
            if got == 0 {
                Ok(())
            } else {
                Err(Error::last_os_error())
            }
        });
        waited.is_err() || unsafe { info.si_pid() } == self.leader
    }

    pub fn members_left(&self) -> usize {
        let leader_done = self.leader_exited();
        members(self.leader)
            .into_iter()
            .filter(|pid| !(leader_done && *pid == self.leader))
            .count()
    }
}

pub fn retry_interrupted(mut call: impl FnMut() -> Result<()>) -> Result<()> {
    loop {
        match call() {
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            outcome => return outcome,
        }
    }
}
