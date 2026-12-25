use crate::{HostCapabilities, OsKind};

pub(crate) const fn os_kind() -> OsKind {
    OsKind::Windows
}

pub(crate) const fn capabilities() -> HostCapabilities {
    HostCapabilities::for_os(OsKind::Windows)
}

pub(crate) fn set_thread_role(role: crate::scheduling::ThreadRole) -> std::io::Result<()> {
    use crate::scheduling::ThreadRole;
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
        THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_NORMAL,
    };
    if role == ThreadRole::SharesLocks {
        save_power()?;
    }
    let priority = match role {
        ThreadRole::Interactive => THREAD_PRIORITY_ABOVE_NORMAL,
        ThreadRole::Utility => THREAD_PRIORITY_BELOW_NORMAL,
        ThreadRole::SharesLocks => THREAD_PRIORITY_NORMAL,
    };
    if unsafe { SetThreadPriority(GetCurrentThread(), priority) } != 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

fn save_power() -> std::io::Result<()> {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadInformation, THREAD_POWER_THROTTLING_CURRENT_VERSION,
        THREAD_POWER_THROTTLING_EXECUTION_SPEED, THREAD_POWER_THROTTLING_STATE,
        ThreadPowerThrottling,
    };
    let efficient = THREAD_POWER_THROTTLING_STATE {
        Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
    };
    let set = unsafe {
        SetThreadInformation(
            GetCurrentThread(),
            ThreadPowerThrottling,
            (&raw const efficient).cast(),
            size_of::<THREAD_POWER_THROTTLING_STATE>() as u32,
        )
    };
    if set != 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

pub(crate) fn start_lowered(
    thread: std::thread::Builder,
    work: impl FnOnce() + Send + 'static,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    let thread = thread.spawn(work)?;
    let _ = lower(&thread);
    Ok(thread)
}

pub(crate) struct Raised;

pub(crate) fn raise(thread: &std::thread::JoinHandle<()>) -> std::io::Result<Raised> {
    use windows_sys::Win32::System::Threading::THREAD_PRIORITY_ABOVE_NORMAL;
    set_priority(thread, THREAD_PRIORITY_ABOVE_NORMAL).map(|()| Raised)
}

pub(crate) fn lower(thread: &std::thread::JoinHandle<()>) -> std::io::Result<()> {
    use windows_sys::Win32::System::Threading::THREAD_PRIORITY_BELOW_NORMAL;
    set_priority(thread, THREAD_PRIORITY_BELOW_NORMAL)
}

fn set_priority(thread: &std::thread::JoinHandle<()>, priority: i32) -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Threading::SetThreadPriority;
    if unsafe { SetThreadPriority(thread.as_raw_handle(), priority) } != 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

pub(crate) fn drained<T>(work: impl FnOnce() -> T) -> T {
    work()
}

#[cfg(test)]
mod tests {
    use crate::{HostCapabilities, NativePlatformCapabilities, OsKind, conformance};

    #[test]
    fn a_background_thread_runs_above_normal_programs_only_while_someone_waits_for_it() {
        use crate::scheduling::BackgroundThread;
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, GetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
            THREAD_PRIORITY_BELOW_NORMAL,
        };
        let (ask, asked) = std::sync::mpsc::channel::<()>();
        let (tell, told) = std::sync::mpsc::channel();
        let thread = BackgroundThread::spawn("waited-for", move || {
            while asked.recv().is_ok() {
                tell.send(unsafe { GetThreadPriority(GetCurrentThread()) })
                    .unwrap();
            }
        })
        .unwrap();
        let priority = || {
            ask.send(()).unwrap();
            told.recv().unwrap()
        };
        for order in 0..3_u32.pow(6) {
            let mut waits = std::collections::VecDeque::new();
            for step in 0..6 {
                match order / 3_u32.pow(step) % 3 {
                    0 => waits.push_back(thread.hurried()),
                    1 => drop(waits.pop_front()),
                    _ => drop(waits.pop_back()),
                }
                let expected = if waits.is_empty() {
                    THREAD_PRIORITY_BELOW_NORMAL
                } else {
                    THREAD_PRIORITY_ABOVE_NORMAL
                };
                assert_eq!(priority(), expected, "order {order}, step {step}");
            }
        }
        drop(ask);
        thread.join().unwrap();
    }

    #[test]
    fn a_thread_that_shares_locks_saves_power_but_is_never_starved() {
        use crate::scheduling::ThreadRole;
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, GetThreadPriority, THREAD_PRIORITY_NORMAL,
        };
        std::thread::spawn(|| {
            assert!(ThreadRole::Utility.apply());
            ThreadRole::SharesLocks.try_apply().unwrap();
            assert_eq!(
                unsafe { GetThreadPriority(GetCurrentThread()) },
                THREAD_PRIORITY_NORMAL
            );
        })
        .join()
        .unwrap();
    }

    #[test]
    fn a_wait_that_starts_before_the_thread_runs_keeps_it_raised() {
        use crate::scheduling::BackgroundThread;
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, GetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
        };
        for turn in 0..500 {
            let (ask, asked) = std::sync::mpsc::channel::<()>();
            let (tell, told) = std::sync::mpsc::channel();
            let thread = BackgroundThread::spawn("waited-for", move || {
                asked.recv().unwrap();
                tell.send(unsafe { GetThreadPriority(GetCurrentThread()) })
                    .unwrap();
            })
            .unwrap();
            let hurried = thread.hurried();
            ask.send(()).unwrap();
            assert_eq!(
                told.recv().unwrap(),
                THREAD_PRIORITY_ABOVE_NORMAL,
                "turn {turn}"
            );
            drop(hurried);
            thread.join().unwrap();
        }
    }

    #[test]
    fn windows_backend_reports_windows_capabilities() {
        assert_eq!(super::os_kind(), OsKind::Windows);
        assert_eq!(
            super::capabilities(),
            HostCapabilities::for_os(OsKind::Windows)
        );
        conformance::assert_capabilities_provider(&NativePlatformCapabilities);
    }
}
