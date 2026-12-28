#[cfg(windows)]
pub use crate::platform::app_icons::file_icon_png;

#[cfg(not(windows))]
pub fn file_icon_png(_: &str, _: f64) -> Option<Vec<u8>> {
    None
}

pub type MenuArt = ();

pub fn prepare_menu_art(
    _: &[ardia_ui::NativeMenuItem],
) -> Option<Box<dyn FnOnce() -> MenuArt + Send>> {
    None
}

pub fn with_menu_art<R>(_: Option<MenuArt>, build: impl FnOnce() -> R) -> R {
    build()
}

pub fn haptic_alignment() {}

#[cfg(not(windows))]
pub fn start_dictation() {}

#[cfg(windows)]
pub fn start_dictation() {
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
        VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };

    let foreground = unsafe { GetForegroundWindow() };
    if foreground.is_null()
        || unsafe {
            GetWindowThreadProcessId(foreground, std::ptr::null_mut()) != GetCurrentThreadId()
        }
        || [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
            .into_iter()
            .any(|vk| unsafe { GetAsyncKeyState(i32::from(vk)) < 0 })
    {
        return;
    }
    let key = |vk, flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let h = u16::from(b'H');
    let chord = [
        key(VK_LWIN, 0),
        key(h, 0),
        key(h, KEYEVENTF_KEYUP),
        key(VK_LWIN, KEYEVENTF_KEYUP),
    ];
    let sent = unsafe { SendInput(4, chord.as_ptr(), size_of::<INPUT>() as i32) };
    if sent != 4 {
        if sent > 0 {
            unsafe { SendInput(2, chord[2..].as_ptr(), size_of::<INPUT>() as i32) };
        }
        log::warn!("Windows voice typing could not be started");
    }
}
