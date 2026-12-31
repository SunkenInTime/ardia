use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use state::WindowId;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Threading::{
    INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, RegisterWaitForSingleObject, UnregisterWait,
    WT_EXECUTEONLYONCE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};

use crate::coordinator::AppCoordinator;
use crate::gpu_access::GpuReading;

pub(crate) type Hardware = i32;

struct Watched {
    stopped: AtomicBool,
    told: AtomicBool,
    exited: Box<dyn Fn() + Send + Sync>,
}

impl Watched {
    fn note_told(&self) {
        self.told.store(true, Ordering::Release);
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
    }

    unsafe fn let_go(self: &Arc<Self>, unregistered: bool) {
        if unregistered && !self.told.load(Ordering::Acquire) {
            unsafe { Arc::decrement_strong_count(Arc::as_ptr(self)) };
        }
    }
}

unsafe extern "system" fn process_exited(context: *mut c_void, _: bool) {
    let watched = unsafe { Arc::from_raw(context.cast::<Watched>().cast_const()) };
    watched.note_told();
    if !watched.is_stopped() {
        (watched.exited)();
    }
}

pub(crate) fn hardware(pid: i32, reading: GpuReading) -> Option<Hardware> {
    (!reading.fell_back()).then_some(pid)
}

pub(crate) struct ExitWatch {
    watched: Arc<Watched>,
    process: isize,
    wait: isize,
}

impl ExitWatch {
    pub(crate) fn new(pid: Hardware, exited: impl Fn() + Send + Sync + 'static) -> Self {
        let watched = Arc::new(Watched {
            stopped: AtomicBool::new(false),
            told: AtomicBool::new(false),
            exited: Box::new(exited),
        });
        let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid as u32) };
        let mut wait: HANDLE = std::ptr::null_mut();
        if process.is_null() {
            check_again(&watched);
        } else {
            let context = Arc::into_raw(watched.clone());
            let watching = unsafe {
                RegisterWaitForSingleObject(
                    &raw mut wait,
                    process,
                    Some(process_exited),
                    context.cast(),
                    INFINITE,
                    WT_EXECUTEONLYONCE,
                )
            } != 0;
            if !watching {
                drop(unsafe { Arc::from_raw(context) });
                log::warn!(
                    "the graphics process can't be watched: {}",
                    std::io::Error::last_os_error()
                );
                check_again(&watched);
            }
        }
        Self {
            watched,
            process: process as isize,
            wait: wait as isize,
        }
    }
}

fn check_again(watched: &Arc<Watched>) {
    let watched = watched.clone();
    let told =
        crate::counted::thread_under("ardia-graphics-exit", crate::counted::token(), move || {
            (watched.exited)()
        });
    if let Err(problem) = told {
        log::warn!("the end of the graphics process wasn't followed up: {problem}");
    }
}

impl Drop for ExitWatch {
    fn drop(&mut self) {
        self.watched.stop();
        unsafe {
            let unregistered = self.wait != 0 && UnregisterWait(self.wait as HANDLE) != 0;
            self.watched.let_go(unregistered);
            if self.process != 0 {
                CloseHandle(self.process as HANDLE);
            }
        }
    }
}

pub(crate) fn in_sight(app: &AppCoordinator, window: &WindowId) -> bool {
    crate::platform::host_window::native_handle(app, window).is_some_and(|handle| unsafe {
        IsWindowVisible(handle.as_ptr()) != 0 && IsIconic(handle.as_ptr()) == 0
    })
}

#[cfg(test)]
mod tests {
    use std::mem::ManuallyDrop;
    use std::process::{Command, Stdio};
    use std::sync::atomic::AtomicU32;
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    fn waiting_child() -> std::process::Child {
        Command::new("cmd.exe")
            .args(["/d", "/c", "set /p wait="])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap()
    }

    #[test]
    fn a_graphics_process_that_ends_wakes_the_check_once() {
        let mut child = waiting_child();
        let (ended, seen) = mpsc::channel();
        let watch = ExitWatch::new(child.id() as i32, move || ended.send(()).unwrap());
        assert!(seen.recv_timeout(Duration::from_millis(50)).is_err());
        drop(child.stdin.take());
        child.wait().unwrap();
        seen.recv_timeout(Duration::from_secs(10)).unwrap();
        drop(watch);
        assert!(seen.recv_timeout(Duration::from_millis(50)).is_err());
    }

    #[test]
    fn a_dropped_watch_stays_silent() {
        let mut child = waiting_child();
        let (ended, seen) = mpsc::channel();
        drop(ExitWatch::new(child.id() as i32, move || {
            let _ = ended.send(());
        }));
        drop(child.stdin.take());
        child.wait().unwrap();
        assert!(seen.recv_timeout(Duration::from_millis(200)).is_err());
    }

    #[test]
    fn a_dropped_watch_lets_go_of_what_it_would_have_told() {
        for ends_first in [false, true] {
            let mut child = waiting_child();
            let kept = Arc::new(());
            let held = kept.clone();
            let (ended, seen) = mpsc::channel();
            let watch = ExitWatch::new(child.id() as i32, move || {
                let _held = &held;
                let _ = ended.send(());
            });
            if ends_first {
                drop(child.stdin.take());
                child.wait().unwrap();
                seen.recv_timeout(Duration::from_secs(10)).unwrap();
            }
            drop(watch);
            for _ in 0..200 {
                if Arc::strong_count(&kept) == 1 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(Arc::strong_count(&kept), 1, "ends first: {ends_first}");
            drop(child.stdin.take());
            child.wait().unwrap();
        }
    }

    #[test]
    fn a_watch_dropped_while_it_tells_lets_go_of_what_it_told() {
        let mut child = waiting_child();
        let kept = Arc::new(());
        let held = kept.clone();
        let own = Arc::new(parking_lot::Mutex::new(None::<ExitWatch>));
        let inside = own.clone();
        let (ended, seen) = mpsc::channel();
        *own.lock() = Some(ExitWatch::new(child.id() as i32, move || {
            let _held = &held;
            drop(inside.lock().take());
            let _ = ended.send(());
        }));
        drop(child.stdin.take());
        child.wait().unwrap();
        seen.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(own.lock().is_none());
        for _ in 0..200 {
            if Arc::strong_count(&kept) == 1 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(Arc::strong_count(&kept), 1);
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Wait {
        Waiting,
        Telling,
        Told,
        Cancelled,
    }

    #[test]
    fn every_order_of_exit_and_drop_releases_the_context_once() {
        const TELLING: u32 = 6;
        const DROPPING: u32 = 3;
        let mut outcomes = std::collections::BTreeSet::new();
        for order in 0u32..1 << (TELLING + DROPPING) {
            if order.count_ones() != DROPPING {
                continue;
            }
            for exits in [false, true] {
                let kept = Arc::new(());
                let held = kept.clone();
                let calls = Arc::new(AtomicU32::new(0));
                let called = calls.clone();
                let watched = Arc::new(Watched {
                    stopped: AtomicBool::new(false),
                    told: AtomicBool::new(false),
                    exited: Box::new(move || {
                        let _held = &held;
                        called.fetch_add(1, Ordering::Relaxed);
                    }),
                });
                let spare = ManuallyDrop::new([watched.clone(), watched.clone()]);
                let raw = Arc::into_raw(watched.clone());
                let mut context = None;
                let mut watch = Some(watched);
                let mut wait = Wait::Waiting;
                let (mut telling, mut dropping) = (0, 0);
                let (mut speaks, mut unregistered) = (false, false);
                for step in 0..TELLING + DROPPING {
                    if order >> step & 1 == 1 {
                        match dropping {
                            0 => watch.as_ref().unwrap().stop(),
                            1 => {
                                unregistered = wait != Wait::Telling;
                                if wait == Wait::Waiting {
                                    wait = Wait::Cancelled;
                                }
                            }
                            _ => {
                                let watched = watch.take().unwrap();
                                unsafe { watched.let_go(unregistered) };
                            }
                        }
                        dropping += 1;
                        continue;
                    }
                    if !exits || wait == Wait::Cancelled {
                        continue;
                    }
                    match telling {
                        0 => wait = Wait::Telling,
                        1 => {
                            let own: Arc<Watched> = unsafe { Arc::from_raw(raw) };
                            own.note_told();
                            context = Some(own);
                        }
                        2 => speaks = !context.as_ref().unwrap().is_stopped(),
                        3 if speaks => (context.as_ref().unwrap().exited)(),
                        3 => {}
                        4 => context = None,
                        _ => wait = Wait::Told,
                    }
                    telling += 1;
                }
                let calls = calls.load(Ordering::Relaxed);
                let left = Arc::strong_count(&spare[0]);
                assert_eq!(left, spare.len(), "{order:b} {exits} {wait:?}");
                drop(ManuallyDrop::into_inner(spare));
                assert_eq!(Arc::strong_count(&kept), 1, "{order:b} {exits}");
                assert_eq!(calls, u32::from(speaks), "{order:b} {exits}");
                assert!(exits || calls == 0);
                outcomes.insert((exits, wait != Wait::Cancelled, unregistered, calls));
            }
        }
        assert_eq!(
            outcomes.into_iter().collect::<Vec<_>>(),
            [
                (false, false, true, 0),
                (true, false, true, 0),
                (true, true, false, 0),
                (true, true, false, 1),
                (true, true, true, 0),
                (true, true, true, 1),
            ]
        );
    }
}
