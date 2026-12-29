use std::path::{Path, PathBuf};

pub(in crate::plugins::folders) fn named_home() -> Option<std::ffi::OsString> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))
}

pub(in crate::plugins::folders) fn earlier_config_folders() -> Vec<PathBuf> {
    let known = |name: &str, folder: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|at| at.is_absolute())
            .map(|at| at.join(folder))
    };
    let web_version = known("LOCALAPPDATA", "Ardia WebUI").map(|at| at.join("config"));
    let first_version = known("APPDATA", "Ardia");
    web_version.into_iter().chain(first_version).collect()
}

pub fn account_home() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::Security::TOKEN_QUERY;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows_sys::Win32::UI::Shell::GetUserProfileDirectoryW;
    let mut token = std::ptr::null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return None;
    }
    let mut length = 0u32;
    unsafe { GetUserProfileDirectoryW(token, std::ptr::null_mut(), &mut length) };
    let mut buffer = vec![0u16; length as usize];
    let read = length > 0
        && unsafe { GetUserProfileDirectoryW(token, buffer.as_mut_ptr(), &mut length) } != 0;
    unsafe { CloseHandle(token) };
    if !read {
        return None;
    }
    let end = buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len());
    let path = PathBuf::from(std::ffi::OsString::from_wide(&buffer[..end]));
    path.is_absolute().then_some(path)
}

pub fn folder_id(path: &Path) -> Option<String> {
    crate::plugins::beneath::Folder::open_chosen(path)
        .ok()?
        .id()
        .ok()
}
