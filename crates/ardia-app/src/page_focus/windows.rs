use std::cell::RefCell;
use std::rc::Rc;

use ardia_state::WindowId;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EVENT_SYSTEM_FOREGROUND, GA_ROOTOWNER, GetAncestor, GetForegroundWindow, WINEVENT_OUTOFCONTEXT,
};

use crate::coordinator::AppCoordinator;

thread_local! {
    static WHEN_FRONT_CHANGES: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

pub(crate) fn window_behind_page(coordinator: &AppCoordinator) -> Option<WindowId> {
    let front = unsafe { GetAncestor(GetForegroundWindow(), GA_ROOTOWNER) } as usize;
    coordinator
        .bridge
        .lock()
        .app_windows
        .iter()
        .find(|(_, handle)| front != 0 && handle.raw() == front)
        .map(|(window, _)| window.clone())
}

pub(crate) fn install(coordinator: &AppCoordinator) {
    let me = coordinator.weak();
    WHEN_FRONT_CHANGES.with_borrow_mut(|when| {
        *when = Some(Rc::new(move || {
            if let Some(app) = me.upgrade() {
                app.post(AppCoordinator::sync_extension_windows_now);
            }
        }));
    });
    unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            std::ptr::null_mut(),
            Some(front_changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };
}

unsafe extern "system" fn front_changed(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if let Some(told) = WHEN_FRONT_CHANGES.with_borrow(Clone::clone) {
        told();
    }
}
