use std::fs::{File, OpenOptions};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY,
    FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_READ, FILE_SHARE_WRITE,
    GetFileInformationByHandle, GetFinalPathNameByHandleW, SYNCHRONIZE, VOLUME_NAME_DOS,
};

use super::{Install, read_install, this_cpu};

pub(super) fn open_held(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .access_mode(FILE_READ_DATA | FILE_READ_ATTRIBUTES | SYNCHRONIZE)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

pub(super) fn single_plain_file(file: &File) -> bool {
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    let read = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } != 0;
    read && info.nNumberOfLinks == 1
        && info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) == 0
}

pub(super) fn open_folder_held(folder: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | SYNCHRONIZE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(folder)
}

pub(super) fn plain_folder(folder: &File) -> bool {
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    let read = unsafe { GetFileInformationByHandle(folder.as_raw_handle(), &mut info) } != 0;
    read && info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0
        && info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT == 0
}

fn final_path(handle: &File) -> Option<PathBuf> {
    let mut buffer = vec![0u16; 2048];
    let written = unsafe {
        GetFinalPathNameByHandleW(
            handle.as_raw_handle(),
            buffer.as_mut_ptr(),
            buffer.len() as u32,
            FILE_NAME_NORMALIZED | VOLUME_NAME_DOS,
        )
    } as usize;
    (written > 0 && written < buffer.len())
        .then(|| PathBuf::from(std::ffi::OsString::from_wide(&buffer[..written])))
}

fn runnable_path(verbatim: &Path) -> PathBuf {
    let text = verbatim.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest)
            if rest.as_bytes().get(1) == Some(&b':') && rest.as_bytes().get(2) == Some(&b'\\') =>
        {
            PathBuf::from(rest)
        }
        _ => verbatim.to_path_buf(),
    }
}

pub(super) fn child_of(folder: &File, file: &File, _path: &Path) -> Option<PathBuf> {
    let folder_path = final_path(folder)?;
    let file_path = final_path(file)?;
    (file_path.parent() == Some(folder_path.as_path())).then(|| runnable_path(&file_path))
}

pub(crate) fn read_current_install() -> Option<Install> {
    let exe = std::env::current_exe().ok()?;
    match read_install(exe.parent()?, this_cpu()) {
        Ok(install) => Some(install),
        Err(reason) => {
            log::info!("[updater] this Windows build doesn't update itself ({reason:?})");
            None
        }
    }
}
