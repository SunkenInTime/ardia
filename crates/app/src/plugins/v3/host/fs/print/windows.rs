use std::fs::File;
use std::os::windows::ffi::OsStrExt as _;
use std::path::Path;

use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

use super::PluginCtx;

pub(super) fn send(_ctx: &PluginCtx, file: File, path: &Path) -> Result<bool, String> {
    drop(file);
    let verb: Vec<u16> = "print".encode_utf16().chain([0]).collect();
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            wide.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    Ok(result as isize > 32)
}
