use std::cell::{Cell, RefCell};
use std::sync::{Arc, Weak};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EVENT_SYSTEM_FOREGROUND, GA_ROOTOWNER, GetAncestor, GetForegroundWindow,
    GetWindowThreadProcessId, WINEVENT_OUTOFCONTEXT,
};

use crate::coordinator::AppCoordinator;

thread_local! {
    static APP: RefCell<Weak<AppCoordinator>> = const { RefCell::new(Weak::new()) };
    static SEEN: Cell<Option<bool>> = const { Cell::new(None) };
}

pub(super) fn ardia_in_front(window_active: bool) -> Option<bool> {
    if cfg!(test) {
        return Some(window_active);
    }
    let front = belongs_to_ardia(unsafe { GetForegroundWindow() });
    SEEN.with(|seen| known(front, seen))
}

fn known(front: Option<bool>, seen: &Cell<Option<bool>>) -> Option<bool> {
    front.or(seen.get())
}

fn belongs_to_ardia(window: HWND) -> Option<bool> {
    let ours = |window| {
        let mut process = 0;
        let thread = unsafe { GetWindowThreadProcessId(window, &raw mut process) };
        (thread != 0).then(|| process == std::process::id())
    };
    let opened_from = unsafe { GetAncestor(window, GA_ROOTOWNER) };
    ours(window).map(|own| own || ours(opened_from) == Some(true))
}

fn turned(seen: &Cell<Option<bool>>, now: Option<bool>) -> bool {
    now.is_some() && seen.replace(now) != now
}

pub(super) fn watch(app: &Arc<AppCoordinator>) {
    APP.replace(Arc::downgrade(app));
    let hook = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            std::ptr::null_mut(),
            Some(foreground_changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };
    if hook.is_null() {
        log::warn!("scripts may hear late that Ardia left the front: the hook failed");
    }
}

unsafe extern "system" fn foreground_changed(
    _hook: HWINEVENTHOOK,
    _event: u32,
    window: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    if SEEN.with(|seen| turned(seen, belongs_to_ardia(window)))
        && let Some(app) = APP.with_borrow(Weak::upgrade)
    {
        app.wake();
    }
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetDesktopWindow, WS_POPUP,
    };

    use super::*;

    fn popup(owner: HWND) -> HWND {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let window = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                WS_POPUP,
                0,
                0,
                10,
                10,
                owner,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        assert!(!window.is_null());
        window
    }

    #[test]
    fn a_page_or_a_picker_over_an_ardia_window_still_counts_as_ardia() {
        let window = popup(std::ptr::null_mut());
        let page = popup(window);
        assert_eq!(belongs_to_ardia(window), Some(true));
        assert_eq!(belongs_to_ardia(page), Some(true));
        assert_eq!(belongs_to_ardia(unsafe { GetDesktopWindow() }), Some(false));
        assert_eq!(belongs_to_ardia(std::ptr::null_mut()), None);
        unsafe { DestroyWindow(window) };
    }

    #[test]
    fn leaving_ardia_is_known_even_when_no_window_is_in_front_for_a_moment() {
        let seen = Cell::new(Some(true));
        assert!(turned(&seen, Some(false)));
        assert_eq!(known(None, &seen), Some(false));
        assert!(!turned(&seen, Some(false)));
        assert_eq!(known(Some(true), &seen), Some(true));
        assert_eq!(known(None, &Cell::new(None)), None);
    }

    #[test]
    fn only_coming_to_the_front_or_leaving_it_wakes_ardia() {
        let seen = Cell::new(None);
        let front = [
            Some(true),
            Some(true),
            None,
            Some(true),
            Some(false),
            None,
            Some(false),
            Some(true),
        ];
        assert_eq!(
            front.map(|now| turned(&seen, now)),
            [true, false, false, false, true, false, false, true]
        );
    }
}
