use crate::store::durable::full_flush_may_fall_back;
use std::io;

pub(crate) fn full_fsync(file: &std::fs::File) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    let done = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_FULLFSYNC) };
    if done != -1 {
        return Ok(());
    }
    let problem = io::Error::last_os_error();
    let refused = problem.raw_os_error().is_some_and(full_flush_may_fall_back);
    if !refused || file.metadata()?.is_dir() {
        return Err(problem);
    }
    if unsafe { libc::fsync(file.as_raw_fd()) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
