use std::fs::OpenOptions;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr::null_mut;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{FARPROC, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::CloudFilters::{CF_HYDRATE_FLAG_NONE, CF_HYDRATE_FLAGS};
use windows_sys::Win32::Storage::FileSystem as fs;
use windows_sys::Win32::System::IO::OVERLAPPED;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::core::{HRESULT, PCSTR, PCWSTR, s, w};

use crate::beneath_windows::{checked_file, is_cloud_placeholder_tag, reparse_tag};
use crate::is_cloud_placeholder_attributes;

type Hydrate =
    unsafe extern "system" fn(HANDLE, i64, i64, CF_HYDRATE_FLAGS, *mut OVERLAPPED) -> HRESULT;

fn optional_windows_function(library: PCWSTR, name: PCSTR) -> FARPROC {
    unsafe {
        let library = LoadLibraryExW(library, null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if library.is_null() {
            return None;
        }
        GetProcAddress(library, name)
    }
}

fn hydrate_function() -> Option<Hydrate> {
    static FOUND: OnceLock<Option<Hydrate>> = OnceLock::new();
    *FOUND.get_or_init(|| {
        optional_windows_function(w!("cldapi.dll"), s!("CfHydratePlaceholder"))
            .map(|found| unsafe { std::mem::transmute::<_, Hydrate>(found) })
    })
}

pub fn is_cloud_placeholder(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    let tail = bytes.strip_prefix(br"\\?\").unwrap_or(bytes);
    if bytes.contains(&0) || tail.iter().any(|&b| b == b'*' || b == b'?') {
        return false;
    }
    let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut data: fs::WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let handle = unsafe { fs::FindFirstFileW(wide.as_ptr(), &mut data) };
    if handle == INVALID_HANDLE_VALUE {
        return false;
    }
    unsafe { fs::FindClose(handle) };
    is_cloud_placeholder_attributes(data.dwFileAttributes)
        && is_cloud_placeholder_tag(data.dwReserved0)
}

pub fn hydrate_cloud_placeholder(path: &Path) -> bool {
    if path.as_os_str().as_encoded_bytes().contains(&0) {
        return false;
    }
    let Ok(file) = OpenOptions::new()
        .access_mode(fs::FILE_READ_ATTRIBUTES | fs::FILE_READ_DATA)
        .custom_flags(fs::FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    else {
        return false;
    };
    let Ok(file) = checked_file(file) else {
        return false;
    };
    if !reparse_tag(&file)
        .ok()
        .flatten()
        .is_some_and(is_cloud_placeholder_tag)
    {
        return false;
    }
    let handle = file.as_raw_handle();
    hydrate_function().is_some_and(|hydrate| unsafe {
        hydrate(handle, 0, -1, CF_HYDRATE_FLAG_NONE, null_mut()) >= 0
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_windows_without_cloud_files_only_lacks_the_function() {
        assert!(hydrate_function().is_some());
        for (library, name) in [
            (w!("ardia-no-such-library.dll"), s!("CfHydratePlaceholder")),
            (w!("cldapi.dll"), s!("ArdiaNoSuchFunction")),
        ] {
            assert!(optional_windows_function(library, name).is_none());
        }
    }
}
