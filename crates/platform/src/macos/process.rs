use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::process::{Child, Command};
use std::ptr::{null, null_mut};
use std::thread;

pub(crate) const SEND_FLAGS: libc::c_int = 0;
pub(crate) const RECEIVE_FLAGS: libc::c_int = 0;

pub(crate) struct ExitWatch {
    queue: OwnedFd,
}

impl ExitWatch {
    pub(crate) fn open(pid: libc::pid_t) -> io::Result<Self> {
        let ident = libc::uintptr_t::try_from(pid).map_err(io::Error::other)?;
        let raw = unsafe { libc::kqueue() };
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        let queue = unsafe { OwnedFd::from_raw_fd(raw) };
        let exit = libc::kevent {
            ident,
            filter: libc::EVFILT_PROC,
            flags: libc::EV_ADD | libc::EV_ONESHOT,
            fflags: libc::NOTE_EXIT,
            data: 0,
            udata: null_mut(),
        };
        if unsafe { libc::kevent(queue.as_raw_fd(), &exit, 1, null_mut(), 0, null()) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { queue })
    }

    pub(crate) fn wait(&self) -> io::Result<()> {
        let mut event = libc::kevent {
            ident: 0,
            filter: 0,
            flags: 0,
            fflags: 0,
            data: 0,
            udata: null_mut(),
        };
        loop {
            let ready =
                unsafe { libc::kevent(self.queue.as_raw_fd(), null(), 0, &mut event, 1, null()) };
            if ready > 0 {
                return Ok(());
            }
            let error = io::Error::last_os_error();
            if ready < 0 && error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }
}

pub(crate) fn spawn_ending_with_this_process(mut command: Command) -> io::Result<Child> {
    command.spawn()
}

pub(crate) fn end_with_the_parent() -> io::Result<()> {
    let parent = unsafe { libc::getppid() };
    let watch = ExitWatch::open(parent)?;
    if parent <= 1 || unsafe { libc::getppid() } != parent {
        return Err(io::Error::new(
            io::ErrorKind::BrokenPipe,
            "the parent process has already ended",
        ));
    }
    thread::Builder::new()
        .name("ardia-parent-exit".into())
        .spawn(move || {
            if watch.wait().is_ok() {
                unsafe {
                    libc::kill(-libc::getpid(), libc::SIGKILL);
                    libc::kill(libc::getpid(), libc::SIGKILL);
                }
            }
        })?;
    Ok(())
}
