use crate::{HostCapabilities, OsKind};

pub(crate) mod process;

pub(crate) const fn os_kind() -> OsKind {
    OsKind::Linux
}

pub(crate) const fn capabilities() -> HostCapabilities {
    HostCapabilities::for_os(OsKind::Linux)
}

pub(crate) fn set_thread_role(role: crate::scheduling::ThreadRole) -> std::io::Result<()> {
    use crate::scheduling::ThreadRole;
    let nice = unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) };
    let target = match role {
        ThreadRole::Interactive if nice == 0 => -2,
        ThreadRole::Utility | ThreadRole::SharesLocks if nice < 5 => 5,
        _ => return Ok(()),
    };
    if unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, target) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

pub(crate) fn start_lowered(
    thread: std::thread::Builder,
    work: impl FnOnce() + Send + 'static,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    thread.spawn(crate::scheduling::background(work))
}

pub(crate) enum Raised {}

pub(crate) fn raise(_: &std::thread::JoinHandle<()>) -> std::io::Result<Raised> {
    Err(std::io::ErrorKind::Unsupported.into())
}

pub(crate) fn lower(_: &std::thread::JoinHandle<()>) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

pub(crate) fn drained<T>(work: impl FnOnce() -> T) -> T {
    work()
}

#[cfg(test)]
mod tests {
    use crate::{HostCapabilities, NativePlatformCapabilities, OsKind, conformance};

    #[test]
    fn linux_backend_reports_linux_capabilities() {
        assert_eq!(super::os_kind(), OsKind::Linux);
        assert_eq!(
            super::capabilities(),
            HostCapabilities::for_os(OsKind::Linux)
        );
        conformance::assert_capabilities_provider(&NativePlatformCapabilities);
    }
}
