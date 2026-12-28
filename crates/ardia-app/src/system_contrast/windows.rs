use std::cell::OnceCell;
use std::sync::Weak;

use windows::UI::ViewManagement::{AccessibilitySettings, UISettings};
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CWPSTRUCT, CallNextHookEx, HC_ACTION, HHOOK, SetWindowsHookExW, UnhookWindowsHookEx,
    WH_CALLWNDPROC, WM_SETTINGCHANGE, WM_THEMECHANGED,
};

use crate::coordinator::{AppCoordinator, ShellEffect};

pub(crate) fn display_options() -> ardia_ui::look::DisplayOptions {
    let increase_contrast = AccessibilitySettings::new()
        .and_then(|settings| settings.HighContrast())
        .unwrap_or(false);
    let effects = UISettings::new()
        .and_then(|settings| settings.AdvancedEffectsEnabled())
        .unwrap_or(true);
    ardia_ui::look::DisplayOptions {
        increase_contrast,
        reduce_transparency: increase_contrast || !effects,
    }
}

pub(crate) fn reduce_motion() -> bool {
    !UISettings::new()
        .and_then(|settings| settings.AnimationsEnabled())
        .unwrap_or(true)
}

struct Observer {
    app: Weak<AppCoordinator>,
    hook: HHOOK,
}

impl Drop for Observer {
    fn drop(&mut self) {
        unsafe { UnhookWindowsHookEx(self.hook) };
    }
}

thread_local! {
    static OBSERVER: OnceCell<Observer> = const { OnceCell::new() };
}

unsafe extern "system" fn settings_changed(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && lparam != 0 {
        let message = unsafe { (*(lparam as *const CWPSTRUCT)).message };
        if matches!(message, WM_SETTINGCHANGE | WM_THEMECHANGED)
            && let Ok(Some(app)) = OBSERVER.try_with(|slot| slot.get()?.app.upgrade())
            && !app.is_shutting_down()
        {
            app.effect(ShellEffect::DisplayOptions(display_options()));
            app.effect(ShellEffect::SystemReduceMotion(reduce_motion()));
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

pub(crate) fn observe(app: Weak<AppCoordinator>) {
    let hook = unsafe {
        SetWindowsHookExW(
            WH_CALLWNDPROC,
            Some(settings_changed),
            std::ptr::null_mut(),
            GetCurrentThreadId(),
        )
    };
    if hook.is_null() {
        log::warn!(
            "Windows accessibility changes could not be observed: {}",
            std::io::Error::last_os_error()
        );
        return;
    }
    OBSERVER.with(|slot| {
        let _ = slot.set(Observer { app, hook });
    });
}
