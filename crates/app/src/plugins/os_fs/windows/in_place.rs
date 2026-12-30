use libloading::os::windows::{LOAD_LIBRARY_SEARCH_SYSTEM32, Library};
use std::fs::File;
use std::io::{self, Seek, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem as fs;
use windows_sys::core::{BOOL, GUID, PCWSTR};

use super::{is_reparse, link_count};
use crate::plugins::beneath::{Folder, file_identity};

type CreateTransactionFn = unsafe extern "system" fn(
    *mut SECURITY_ATTRIBUTES,
    *mut GUID,
    u32,
    u32,
    u32,
    u32,
    PCWSTR,
) -> HANDLE;
type CommitTransactionFn = unsafe extern "system" fn(HANDLE) -> BOOL;

struct Transactions {
    _library: libloading::Library,
    create: CreateTransactionFn,
    commit: CommitTransactionFn,
}

static KTM: std::sync::LazyLock<io::Result<Transactions>> = std::sync::LazyLock::new(|| {
    let ktm: libloading::Library =
        unsafe { Library::load_with_flags("ktmw32.dll", LOAD_LIBRARY_SEARCH_SYSTEM32) }
            .map_err(io::Error::other)?
            .into();
    Ok(Transactions {
        create: *unsafe { ktm.get(b"CreateTransaction\0") }.map_err(io::Error::other)?,
        commit: *unsafe { ktm.get(b"CommitTransaction\0") }.map_err(io::Error::other)?,
        _library: ktm,
    })
});

pub(crate) fn rewrite(
    folder: &Folder,
    name: &str,
    replacement: &[u8],
    is_expected: impl FnOnce(&mut File) -> io::Result<bool>,
    before_commit: impl FnOnce() -> io::Result<()>,
) -> io::Result<bool> {
    transaction(|tx| {
        if !stage_rewrite(tx, folder, name, replacement, is_expected)? {
            return Ok(false);
        }
        before_commit()?;
        Ok(true)
    })
}

pub(crate) struct Transaction(OwnedHandle);

pub(crate) fn transaction(
    stage: impl FnOnce(&Transaction) -> io::Result<bool>,
) -> io::Result<bool> {
    let functions = KTM
        .as_ref()
        .map_err(|error| io::Error::other(error.to_string()))?;
    let raw = unsafe { (functions.create)(null_mut(), null_mut(), 0, 0, 0, 0, null()) };
    if raw == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let transaction = Transaction(unsafe { OwnedHandle::from_raw_handle(raw) });
    if !stage(&transaction)? {
        return Ok(false);
    }
    if unsafe { (functions.commit)(transaction.0.as_raw_handle()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(true)
}

pub(crate) fn stage_rewrite(
    transaction: &Transaction,
    folder: &Folder,
    name: &str,
    replacement: &[u8],
    is_expected: impl FnOnce(&mut File) -> io::Result<bool>,
) -> io::Result<bool> {
    let pinned = folder.open_regular(name)?;
    let path = folder.path()?.join(name);
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let handle = unsafe {
        fs::CreateFileTransactedW(
            wide.as_ptr(),
            fs::FILE_GENERIC_READ | fs::FILE_GENERIC_WRITE,
            fs::FILE_SHARE_READ,
            null(),
            fs::OPEN_EXISTING,
            fs::FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
            transaction.0.as_raw_handle(),
            null(),
            null(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let mut file = unsafe { File::from_raw_handle(handle) };
    let meta = file.metadata()?;
    if !meta.is_file()
        || is_reparse(&meta)
        || link_count(&file) != Some(1)
        || file_identity(&file)? != file_identity(&pinned)?
    {
        return Ok(false);
    }
    drop(pinned);
    if !is_expected(&mut file)? {
        return Ok(false);
    }
    file.rewind()?;
    file.write_all(replacement)?;
    file.set_len(replacement.len() as u64)?;
    Ok(true)
}
