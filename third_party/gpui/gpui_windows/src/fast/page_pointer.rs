use std::cell::Cell;

use gpui_util::ResultExt as _;
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::{
        Controls::WM_MOUSELEAVE,
        Input::KeyboardAndMouse::TME_LEAVE,
        WindowsAndMessaging::{
            CallNextHookEx, GA_ROOT, GW_OWNER, GetAncestor, GetClassNameW, GetWindow, HC_ACTION,
            MSG, PM_REMOVE, PostMessageW, SetWindowsHookExW, WH_GETMESSAGE, WM_MOUSEMOVE,
        },
    },
};

use crate::{WINDOW_CLASS_NAME, WM_GPUI_PAGE_POINTER};

thread_local! {
    static WATCHING: Cell<bool> = const { Cell::new(false) };
    static PAGE_AND_WINDOW: Cell<(HWND, HWND)> = Cell::default();
}

pub(crate) fn watch() {
    if WATCHING.get() {
        return;
    }
    let hook = unsafe {
        SetWindowsHookExW(
            WH_GETMESSAGE,
            Some(message_hook),
            None,
            GetCurrentThreadId(),
        )
    };
    WATCHING.set(hook.log_err().is_some());
}

unsafe extern "system" fn message_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && wparam.0 == PM_REMOVE.0 as usize && lparam.0 != 0 {
        let message = unsafe { std::ptr::read_unaligned(lparam.0 as *const MSG) };
        match message.message {
            WM_MOUSEMOVE => moved_over(message.hwnd),
            WM_MOUSELEAVE => left(message.hwnd),
            _ => {}
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn moved_over(page: HWND) {
    let (current, previous) = PAGE_AND_WINDOW.get();
    if current == page {
        return;
    }
    let window = window_hosting(page).unwrap_or_default();
    PAGE_AND_WINDOW.set((page, window));
    if previous != window {
        tell(previous, HWND::default());
    }
    if !window.is_invalid() {
        crate::fast::pointer_exit::track(page, TME_LEAVE);
    }
    tell(window, page);
}

fn left(page: HWND) {
    let (current, window) = PAGE_AND_WINDOW.get();
    if current == page {
        PAGE_AND_WINDOW.take();
        tell(window, HWND::default());
    }
}

fn tell(window: HWND, page: HWND) {
    if !window.is_invalid() {
        let page = WPARAM(page.0 as usize);
        unsafe { PostMessageW(Some(window), WM_GPUI_PAGE_POINTER, page, LPARAM(0)) }.log_err();
    }
}

fn window_hosting(page: HWND) -> Option<HWND> {
    let root = unsafe { GetAncestor(page, GA_ROOT) };
    if is_gpui_window(root) {
        return (root != page).then_some(root);
    }
    unsafe { GetWindow(root, GW_OWNER) }
        .ok()
        .filter(|owner| is_gpui_window(*owner))
}

fn is_gpui_window(window: HWND) -> bool {
    let mut name = [0u16; 64];
    let length = unsafe { GetClassNameW(window, &mut name) }.max(0) as usize;
    name[..length] == *unsafe { WINDOW_CLASS_NAME.as_wide() }
}
