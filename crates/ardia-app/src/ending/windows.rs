use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, PROCESS_TERMINATE, TerminateProcess,
};

pub(crate) fn end_process(code: i32) -> ! {
    unsafe {
        TerminateProcess(GetCurrentProcess(), code as u32);
        libc::_exit(code)
    }
}

pub(crate) fn end_child(pid: u32) -> bool {
    let handle = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
    if handle.is_null() {
        return false;
    }
    let process = unsafe { OwnedHandle::from_raw_handle(handle) };
    unsafe { TerminateProcess(process.as_raw_handle(), 1) != 0 }
}
