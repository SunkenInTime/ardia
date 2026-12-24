use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use ardia_state::WindowId;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Threading::{
    INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, RegisterWaitForSingleObject, UnregisterWait,
    WT_EXECUTEONLYONCE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};

use crate::coordinator::AppCoordinator;
use crate::gpu_access::GpuReading;

pub(crate) type Hardware = i32;

type Exited = Arc<dyn Fn() + Send + Sync>;

static WATCHED: Mutex<Option<HashMap<usize, Exited>>> = Mutex::new(None);
static NEXT: AtomicUsize = AtomicUsize::new(1);

fn with_watched<R>(run: impl FnOnce(&mut HashMap<usize, Exited>) -> R) -> R {
    let mut watched = WATCHED.lock().unwrap_or_else(PoisonError::into_inner);
    run(watched.get_or_insert_with(HashMap::new))
}

unsafe extern "system" fn process_exited(context: *mut c_void, _: bool) {
    let exited = with_watched(|watched| watched.get(&(context as usize)).cloned());
    if let Some(exited) = exited {
        exited();
    }
}

pub(crate) fn hardware(pid: i32, reading: GpuReading) -> Option<Hardware> {
    (!reading.fell_back()).then_some(pid)
}

pub(crate) struct ExitWatch {
    id: usize,
    process: isize,
    wait: isize,
}

impl ExitWatch {
    pub(crate) fn new(pid: Hardware, exited: impl Fn() + Send + Sync + 'static) -> Self {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let exited: Exited = Arc::new(exited);
        let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid as u32) };
        let mut wait: HANDLE = std::ptr::null_mut();
        if process.is_null() {
            std::thread::spawn(move || exited());
        } else {
            with_watched(|watched| watched.insert(id, exited));
            let watching = unsafe {
                RegisterWaitForSingleObject(
                    &raw mut wait,
                    process,
                    Some(process_exited),
                    id as *const c_void,
                    INFINITE,
                    WT_EXECUTEONLYONCE,
                )
            } != 0;
            if !watching {
                log::warn!(
                    "the graphics process can't be watched: {}",
                    std::io::Error::last_os_error()
                );
            }
        }
        Self {
            id,
            process: process as isize,
            wait: wait as isize,
        }
    }
}

impl Drop for ExitWatch {
    fn drop(&mut self) {
        with_watched(|watched| watched.remove(&self.id));
        unsafe {
            if self.wait != 0 {
                UnregisterWait(self.wait as HANDLE);
            }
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
    use std::process::{Command, Stdio};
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
}
