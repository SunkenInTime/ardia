#[path = "windows/in_place.rs"]
mod in_place;
pub(crate) use in_place::{rewrite, stage_rewrite, transaction};

pub(crate) mod process {
    pub(crate) use super::strip_verbatim_str;
    pub use super::{live_since as process_live_since, start_token as process_start_token};
}

pub(crate) fn strip_verbatim_str(text: &str) -> String {
    if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{unc}");
    }
    if let Some(local) = text.strip_prefix(r"\\?\") {
        return local.to_owned();
    }
    text.to_owned()
}

pub fn is_reparse(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
        != 0
}

pub fn link_count(file: &std::fs::File) -> Option<u64> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem as file_system;
    let mut info: file_system::FILE_STANDARD_INFO = unsafe { std::mem::zeroed() };
    let read = unsafe {
        file_system::GetFileInformationByHandleEx(
            file.as_raw_handle(),
            file_system::FileStandardInfo,
            (&raw mut info).cast(),
            std::mem::size_of::<file_system::FILE_STANDARD_INFO>() as u32,
        )
    };
    (read != 0).then_some(u64::from(info.NumberOfLinks))
}

pub(crate) mod pointer {
    use crate::plugins::os_fs::busy::publish;
    use crate::plugins::os_fs::pointer::LIMIT;
    use crate::plugins::os_fs::version_file::{read_whole, text_of};
    use std::path::Path;

    pub fn read(folder: &Path, name: &str) -> Option<String> {
        let folder = crate::plugins::beneath::Folder::open(folder).ok()?;
        read_whole(
            || folder.read_in_one_step(name, LIMIT).ok()?,
            std::thread::sleep,
        )
    }

    pub fn swap(folder: &Path, name: &str, target: &std::ffi::OsStr) -> bool {
        let Some(target) = target.to_str() else {
            return false;
        };
        let text = text_of(target);
        if target.is_empty() || text.len() > LIMIT || target.contains(['\r', '\n', '\0']) {
            return false;
        }
        let swapped = |folder: crate::plugins::beneath::Folder| {
            publish(
                || super::rewrite(&folder, name, text.as_bytes(), |_| Ok(true), || Ok(())),
                || folder.replace(name, text.as_bytes()),
                std::thread::sleep,
            )
        };
        crate::plugins::beneath::Folder::open(folder)
            .and_then(swapped)
            .is_ok()
    }

    pub fn remove(folder: &Path, name: &str) -> bool {
        read(folder, name).is_some()
            && crate::plugins::beneath::Folder::open(folder)
                .and_then(|folder| folder.delete_regular(name))
                .is_ok()
    }
}

use windows_sys::Win32::Foundation as win;
use windows_sys::Win32::System::Threading as threading;

const WINDOWS_EPOCH_DIFF_SECS: u64 = 11_644_473_600;

pub fn live_since(pid: u32, written_secs: u64) -> bool {
    started_ticks(pid)
        .and_then(|ticks| (ticks / 10_000_000).checked_sub(WINDOWS_EPOCH_DIFF_SECS))
        .is_some_and(|started| {
            started <= written_secs.saturating_add(crate::plugins::os_fs::START_SLACK_SECS)
        })
}

pub fn start_token(pid: u32) -> Option<String> {
    started_ticks(pid).map(|ticks| ticks.to_string())
}

fn started_ticks(pid: u32) -> Option<u64> {
    if pid == 0 {
        return None;
    }
    let handle = unsafe {
        threading::OpenProcess(
            threading::PROCESS_QUERY_LIMITED_INFORMATION | threading::PROCESS_SYNCHRONIZE,
            0,
            pid,
        )
    };
    if handle.is_null() {
        return None;
    }
    let running = unsafe { threading::WaitForSingleObject(handle, 0) } == win::WAIT_TIMEOUT;
    let mut exit_code = 0u32;
    let still_active = unsafe { threading::GetExitCodeProcess(handle, &mut exit_code) } != 0
        && exit_code == win::STILL_ACTIVE as u32;
    let empty = win::FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut creation, mut exit, mut kernel, mut user) = (empty, empty, empty, empty);
    let timed = unsafe {
        threading::GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user)
    } != 0;
    unsafe { win::CloseHandle(handle) };
    if !(running && still_active && timed) {
        return None;
    }
    Some((u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime))
}
