use std::io;
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};

use ardia_platform::process::{end_with_the_parent, spawn_ending_with_this_process};

use super::{COMMAND_BUFFER_BYTES, EngineChannel};

#[path = "unix/handles.rs"]
pub mod handles;
#[cfg(test)]
#[path = "unix/tests.rs"]
mod tests;

pub(super) struct Tree;

pub(super) fn spawn(mut command: Command) -> io::Result<(Child, Tree, EngineChannel)> {
    let (parent, child_end) = UnixStream::pair()?;
    bound_buffer(&parent, libc::SO_SNDBUF)?;
    bound_buffer(&child_end, libc::SO_RCVBUF)?;
    command
        .stdin(Stdio::from(OwnedFd::from(child_end)))
        .stdout(Stdio::inherit())
        .process_group(0);
    let reader = parent.try_clone()?;
    let child = spawn_ending_with_this_process(command)?;
    Ok((
        child,
        Tree,
        EngineChannel {
            reader: Box::new(reader),
            writer: Box::new(parent),
        },
    ))
}

pub fn engine_side_channel() -> io::Result<EngineChannel> {
    end_with_the_parent()?;
    let socket = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    let reader = socket.try_clone()?;
    Ok(EngineChannel {
        reader: Box::new(reader),
        writer: Box::new(socket),
    })
}

fn bound_buffer(socket: &impl AsRawFd, option: libc::c_int) -> io::Result<()> {
    let bytes = libc::c_int::try_from(COMMAND_BUFFER_BYTES).unwrap_or(libc::c_int::MAX);
    let size = libc::socklen_t::try_from(std::mem::size_of::<libc::c_int>()).unwrap_or(4);
    let status = unsafe {
        libc::setsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            option,
            (&raw const bytes).cast(),
            size,
        )
    };
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

impl Tree {
    pub(super) fn signal(&self, child: &mut Child, reaped: bool) -> io::Result<()> {
        if reaped {
            return Ok(());
        }
        let Ok(group) = libc::pid_t::try_from(child.id()) else {
            return child.kill();
        };
        if unsafe { libc::kill(-group, libc::SIGKILL) } == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) {
            return Ok(());
        }
        child.kill().map_err(|_| error)
    }

    pub(super) fn is_empty(&self, leader: &Child) -> io::Result<bool> {
        let group = libc::pid_t::try_from(leader.id()).map_err(io::Error::other)?;
        let found = unsafe { libc::kill(-group, 0) } == 0;
        Ok(!found && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH))
    }
}
