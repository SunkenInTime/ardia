use std::io;
use std::process::{Child, Command};

use crate::native::process as native;

pub const SEND_HANDLES_FLAGS: libc::c_int = native::SEND_FLAGS;
pub const RECEIVE_HANDLES_FLAGS: libc::c_int = native::RECEIVE_FLAGS;

pub struct ExitWatch(Watch);

enum Watch {
    Native(native::ExitWatch),
    Child(libc::id_t),
}

impl ExitWatch {
    pub fn of(child: &Child) -> io::Result<Self> {
        let pid = libc::pid_t::try_from(child.id()).map_err(io::Error::other)?;
        let watch = native::ExitWatch::open(pid);
        Ok(Self(watch.map_or(Watch::Child(child.id()), Watch::Native)))
    }

    pub fn wait(&self) -> io::Result<()> {
        match &self.0 {
            Watch::Native(watch) => watch.wait(),
            Watch::Child(pid) => wait_without_reaping(*pid),
        }
    }
}

fn wait_without_reaping(pid: libc::id_t) -> io::Result<()> {
    let mut exit: libc::siginfo_t = unsafe { std::mem::zeroed() };
    while unsafe { libc::waitid(libc::P_PID, pid, &mut exit, libc::WEXITED | libc::WNOWAIT) } != 0 {
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
    Ok(())
}

pub fn spawn_ending_with_this_process(command: Command) -> io::Result<Child> {
    native::spawn_ending_with_this_process(command)
}

pub fn end_with_the_parent() -> io::Result<()> {
    native::end_with_the_parent()
}

#[cfg(test)]
mod tests {
    use std::process::Stdio;

    use super::*;

    fn child_that_ends_with_its_stdin() -> Child {
        let child = Command::new("cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn();
        assert!(child.is_ok(), "{:?}", child.as_ref().err());
        let Ok(child) = child else {
            unreachable!("checked above")
        };
        child
    }

    #[test]
    fn every_kind_of_watch_sees_an_exit_before_and_after_it_happens_and_never_reaps() {
        for by_child in [false, true] {
            for ended_first in [false, true] {
                let mut child = child_that_ends_with_its_stdin();
                let stdin = child.stdin.take();
                if ended_first {
                    drop(stdin);
                    assert!(wait_without_reaping(child.id()).is_ok());
                } else {
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(20));
                        drop(stdin);
                    });
                }
                let watch = if by_child {
                    Ok(ExitWatch(Watch::Child(child.id())))
                } else {
                    ExitWatch::of(&child)
                };
                let seen = watch.and_then(|watch| watch.wait());
                assert!(seen.is_ok(), "{by_child} {ended_first}: {seen:?}");
                assert!(
                    wait_without_reaping(child.id()).is_ok(),
                    "the watch reaped the child, which frees its pid for reuse"
                );
                assert!(child.wait().is_ok_and(|status| status.success()));
            }
        }
    }
}
