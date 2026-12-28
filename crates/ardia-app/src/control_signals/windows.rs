use std::cell::{Cell, RefCell};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Power::{HPOWERNOTIFY, RegisterSuspendResumeNotification};
use windows_sys::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, HWND_MESSAGE,
    PBT_APMRESUMEAUTOMATIC, PBT_APMSUSPEND, RegisterClassW, WM_POWERBROADCAST,
    WM_WTSSESSION_CHANGE, WNDCLASSW, WTS_SESSION_LOCK,
};

pub fn seconds_since_input() -> f64 {
    let mut last = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    if unsafe { GetLastInputInfo(&raw mut last) } == 0 {
        return 0.0;
    }
    seconds_between(last.dwTime, unsafe { GetTickCount() })
}

const LATEST_EARLY_READING_MS: u32 = 60_000;

fn seconds_between(last: u32, now: u32) -> f64 {
    let passed = now.wrapping_sub(last);
    if passed > u32::MAX - LATEST_EARLY_READING_MS {
        return 0.0;
    }
    f64::from(passed) / 1000.0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Signal {
    Sleep,
    Wake,
    Locked,
}

fn signal_of(message: u32, wparam: usize) -> Option<Signal> {
    match (message, wparam as u32) {
        (WM_POWERBROADCAST, PBT_APMSUSPEND) => Some(Signal::Sleep),
        (WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC) => Some(Signal::Wake),
        (WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK) => Some(Signal::Locked),
        _ => None,
    }
}

type WhenLocked = std::rc::Rc<dyn Fn()>;

thread_local! {
    static LISTENER: Cell<isize> = const { Cell::new(0) };
    static WHEN_LOCKED: RefCell<Vec<WhenLocked>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn listener_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match signal_of(message, wparam) {
        Some(Signal::Sleep) => crate::control_signals::note_sleep(true),
        Some(Signal::Wake) => crate::control_signals::note_sleep(false),
        Some(Signal::Locked) => {
            let told = WHEN_LOCKED.with_borrow(Clone::clone);
            for locked in told {
                locked();
            }
        }
        None => return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
    1
}

fn listen() {
    if LISTENER.get() != 0 {
        return;
    }
    let class_name = windows_sys::w!("ArdiaSystemSignals");
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    let class = WNDCLASSW {
        lpfnWndProc: Some(listener_proc),
        hInstance: instance,
        lpszClassName: class_name,
        ..WNDCLASSW::default()
    };
    unsafe { RegisterClassW(&raw const class) };
    let window = unsafe {
        CreateWindowExW(
            0,
            class_name,
            std::ptr::null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        )
    };
    if window.is_null() {
        log::warn!(
            "sleep, wake and screen lock can't be followed: {}",
            std::io::Error::last_os_error()
        );
        return;
    }
    LISTENER.set(window as isize);
    let power: HPOWERNOTIFY =
        unsafe { RegisterSuspendResumeNotification(window, DEVICE_NOTIFY_WINDOW_HANDLE) };
    if power == 0 {
        log::warn!(
            "sleep and wake can't be followed: {}",
            std::io::Error::last_os_error()
        );
    }
    if unsafe { WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION) } == 0 {
        log::warn!(
            "the screen lock can't be followed: {}",
            std::io::Error::last_os_error()
        );
    }
}

pub fn observe() {
    if LISTENER.get() == 0 {
        log::debug!("sleep, wake and screen lock are followed once the app is on screen");
    }
}

pub(crate) fn when_locked(locked: impl Fn() + 'static) {
    WHEN_LOCKED.with_borrow_mut(|told| told.push(std::rc::Rc::new(locked)));
    listen();
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageW, WTS_SESSION_UNLOCK};

    use super::*;

    #[test]
    fn idle_time_survives_the_tick_counter_wrapping() {
        assert_eq!(seconds_between(1_000, 4_500), 3.5);
        assert_eq!(seconds_between(u32::MAX - 999, 1_000), 2.0);
        assert_eq!(seconds_between(1_001, 1_000), 0.0);
        let thirty_days = 30 * 24 * 60 * 60 * 1_000;
        assert_eq!(seconds_between(0, thirty_days), 2_592_000.0);
        assert!(seconds_since_input() >= 0.0);
    }

    #[test]
    fn a_lock_reaches_every_listener_and_an_unlock_none() {
        std::thread::spawn(|| {
            let locks = std::rc::Rc::new(Cell::new(0));
            for _ in 0..2 {
                let locks = locks.clone();
                when_locked(move || locks.set(locks.get() + 1));
            }
            let window = LISTENER.get() as HWND;
            assert!(!window.is_null());
            unsafe {
                SendMessageW(window, WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK as usize, 1);
                assert_eq!(locks.get(), 0);
                SendMessageW(window, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as usize, 1);
            }
            assert_eq!(locks.get(), 2);
        })
        .join()
        .unwrap();
    }

    #[test]
    fn only_suspend_and_resume_count_as_sleep() {
        assert_eq!(
            signal_of(WM_POWERBROADCAST, PBT_APMSUSPEND as usize),
            Some(Signal::Sleep)
        );
        assert_eq!(
            signal_of(WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC as usize),
            Some(Signal::Wake)
        );
        assert_eq!(signal_of(WM_POWERBROADCAST, 0x8013), None);
    }
}
