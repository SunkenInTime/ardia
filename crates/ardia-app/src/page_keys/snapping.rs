use std::cell::{Cell, RefCell};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    VK_DOWN, VK_HOME, VK_LEFT, VK_LWIN, VK_RIGHT, VK_RWIN, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HC_ACTION, HHOOK, IsWindow, KBDLLHOOKSTRUCT, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use super::{KEYBOARD, hosted_page_owner};

const VK_Z: u16 = 0x5A;

struct Held {
    owner: isize,
    page: isize,
    lent: bool,
    hook: isize,
}

thread_local! {
    static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
    static WATCHES_KEYS: Cell<bool> = const { Cell::new(true) };
}

fn is_windows_key(key: usize) -> bool {
    key == usize::from(VK_LWIN) || key == usize::from(VK_RWIN)
}

fn arranges_the_window(key: u32) -> bool {
    [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_HOME, VK_Z]
        .into_iter()
        .any(|arranging| u32::from(arranging) == key)
}

pub(super) fn note(message: u32, target: HWND, key: usize) {
    if !is_windows_key(key) {
        return;
    }
    match message {
        WM_KEYDOWN | WM_SYSKEYDOWN => press(target),
        WM_KEYUP | WM_SYSKEYUP => release(),
        _ => {}
    }
}

fn press(target: HWND) {
    if HELD.with_borrow(Option::is_some) {
        return;
    }
    let Some(owner) = hosted_page_owner(target) else {
        return;
    };
    let hook = if WATCHES_KEYS.get() {
        unsafe {
            SetWindowsHookExW(
                WH_KEYBOARD_LL,
                Some(key_seen),
                GetModuleHandleW(std::ptr::null()),
                0,
            )
        }
    } else {
        std::ptr::null_mut()
    };
    HELD.set(Some(Held {
        owner,
        page: target as isize,
        lent: false,
        hook: hook as isize,
    }));
}

fn lend_keyboard_to_the_window() {
    let wanted = HELD.with_borrow_mut(|held| {
        let held = held.as_mut().filter(|held| !held.lent)?;
        held.lent = true;
        Some(held.owner)
    });
    if let Some(owner) = wanted {
        (KEYBOARD.get().give)(owner as HWND);
    }
}

fn release() {
    let Some(held) = HELD.take() else {
        return;
    };
    if held.hook != 0 {
        unsafe { UnhookWindowsHookEx(held.hook as HHOOK) };
    }
    let keyboard = KEYBOARD.get();
    let still_lent = held.lent && (keyboard.holder)() == held.owner as HWND;
    if still_lent && unsafe { IsWindow(held.page as HWND) } != 0 {
        (keyboard.give)(held.page as HWND);
    }
}

unsafe extern "system" fn key_seen(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && lparam != 0 {
        let key = unsafe { (*(lparam as *const KBDLLHOOKSTRUCT)).vkCode };
        match wparam as u32 {
            WM_KEYDOWN | WM_SYSKEYDOWN if arranges_the_window(key) => lend_keyboard_to_the_window(),
            WM_KEYUP | WM_SYSKEYUP if is_windows_key(key as usize) => release(),
            _ => {}
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

#[cfg(test)]
pub(super) fn arrange_without_a_hook(key: u32) {
    WATCHES_KEYS.set(false);
    if arranges_the_window(key) {
        lend_keyboard_to_the_window();
    }
}
