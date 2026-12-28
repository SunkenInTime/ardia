use std::cell::{Cell, RefCell};

use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
        WindowsAndMessaging::*,
    },
};

thread_local! {
    static WINDOWS: RefCell<Vec<HWND>> = const { RefCell::new(Vec::new()) };
    static WATCH: Cell<Option<HWINEVENTHOOK>> = const { Cell::new(None) };
}

pub(crate) fn follow_owned_windows(hwnd: HWND, follow: bool) {
    let none_left = WINDOWS.with_borrow_mut(|windows| {
        windows.retain(|window| *window != hwnd);
        if follow {
            windows.push(hwnd);
        }
        windows.is_empty()
    });
    match (none_left, WATCH.get()) {
        (false, None) => {
            let hook = unsafe {
                SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(foreground_changed),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                )
            };
            if !hook.is_invalid() {
                WATCH.set(Some(hook));
            }
        }
        (true, Some(hook)) => {
            unsafe {
                let _ = UnhookWinEvent(hook);
            }
            WATCH.set(None);
        }
        _ => {}
    }
}

pub(crate) fn frame_activated(hwnd: HWND, wparam: WPARAM) -> Option<isize> {
    let followed = WATCH.get().is_some() && WINDOWS.with_borrow(|windows| windows.contains(&hwnd));
    (followed && wparam.0 == 0 && owns_foreground(hwnd)).then(|| draw_frame(hwnd, true))
}

fn owns_foreground(hwnd: HWND) -> bool {
    let front = unsafe { GetForegroundWindow() };
    front == hwnd || unsafe { GetAncestor(front, GA_ROOTOWNER) } == hwnd
}

fn draw_frame(hwnd: HWND, active: bool) -> isize {
    unsafe { DefWindowProcW(hwnd, WM_NCACTIVATE, WPARAM(active.into()), LPARAM(0)).0 }
}

unsafe extern "system" fn foreground_changed(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _window: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    for hwnd in WINDOWS.with_borrow(Clone::clone) {
        draw_frame(hwnd, owns_foreground(hwnd));
    }
}
