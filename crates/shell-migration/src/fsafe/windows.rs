use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, RawHandle};
use std::ptr::{null, null_mut};

use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Wdk::Storage::FileSystem::{
    FileDispositionInformationEx, FileRenameInformation, FileRenameInformationEx, NtCreateFile,
    NtSetInformationFile, FILE_CREATE, FILE_DIRECTORY_FILE, FILE_DISPOSITION_DELETE,
    FILE_DISPOSITION_INFORMATION_EX, FILE_DISPOSITION_POSIX_SEMANTICS, FILE_NON_DIRECTORY_FILE,
    FILE_OPEN, FILE_OPEN_IF, FILE_OPEN_REPARSE_POINT, FILE_RENAME_INFORMATION,
    FILE_RENAME_POSIX_SEMANTICS, FILE_RENAME_REPLACE_IF_EXISTS, FILE_SYNCHRONOUS_IO_NONALERT,
};
use windows_sys::Win32::Foundation::{
    RtlNtStatusToDosError, HANDLE, NTSTATUS, OBJ_CASE_INSENSITIVE, UNICODE_STRING,
};
use windows_sys::Win32::Storage::FileSystem::{
    FileDispositionInfo, FileFullDirectoryInfo, FileFullDirectoryRestartInfo,
    GetFileInformationByHandleEx, SetFileInformationByHandle, DELETE, FILE_ADD_FILE,
    FILE_ADD_SUBDIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_DISPOSITION_INFO, FILE_FULL_DIR_INFO,
    FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE, SYNCHRONIZE,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

use super::{kind_of, unsafe_path, Access, Entry, Opening};

const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const ERROR_DIRECTORY: i32 = 267;
const ERROR_FILE_NOT_FOUND: i32 = 2;
const ERROR_PATH_NOT_FOUND: i32 = 3;
const ERROR_NO_MORE_FILES: i32 = 18;
const ERROR_CANT_ACCESS_FILE: i32 = 1920;
const ERROR_STOPPED_ON_SYMLINK: i32 = 681;
const ERROR_SHARING_VIOLATION: i32 = 32;

pub struct HeldLock {
    file: File,
}

impl HeldLock {
    pub(super) fn new(file: File, _dir: &File, _name: &str) -> io::Result<HeldLock> {
        Ok(HeldLock { file })
    }
}

impl Drop for HeldLock {
    fn drop(&mut self) {
        let _ = delete_when_closed(&self.file);
    }
}

fn status_error(status: NTSTATUS) -> io::Error {
    io::Error::from_raw_os_error(unsafe { RtlNtStatusToDosError(status) } as i32)
}

fn handle(file: &File) -> HANDLE {
    file.as_raw_handle() as HANDLE
}

fn nt_open(
    dir: &File,
    name: &str,
    access: u32,
    disposition: u32,
    options: u32,
) -> io::Result<File> {
    nt_open_shared(
        dir,
        name,
        access,
        disposition,
        options,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
    )
}

fn nt_open_shared(
    dir: &File,
    name: &str,
    access: u32,
    disposition: u32,
    options: u32,
    share: u32,
) -> io::Result<File> {
    let wide: Vec<u16> = name.encode_utf16().collect();
    let bytes = u16::try_from(wide.len() * 2).map_err(|_| unsafe_path(name.into()))?;
    let object_name = UNICODE_STRING {
        Length: bytes,
        MaximumLength: bytes,
        Buffer: wide.as_ptr() as *mut u16,
    };
    let attributes = OBJECT_ATTRIBUTES {
        Length: std::mem::size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: handle(dir),
        ObjectName: &object_name,
        Attributes: OBJ_CASE_INSENSITIVE,
        SecurityDescriptor: null(),
        SecurityQualityOfService: null(),
    };
    let mut opened: HANDLE = null_mut();
    let mut status_block: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
    let status = unsafe {
        NtCreateFile(
            &mut opened,
            access,
            &attributes,
            &mut status_block,
            null(),
            FILE_ATTRIBUTE_NORMAL,
            share,
            disposition,
            options | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            null(),
            0,
        )
    };
    if status < 0 {
        return Err(status_error(status));
    }
    Ok(unsafe { File::from_raw_handle(opened as RawHandle) })
}

fn missing(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND)
    )
}

fn folder_access(access: Access) -> u32 {
    let traverse = FILE_TRAVERSE | FILE_READ_ATTRIBUTES | SYNCHRONIZE;
    match access {
        Access::Traverse => traverse,
        Access::Read => traverse | FILE_LIST_DIRECTORY,
        Access::Write => traverse | FILE_LIST_DIRECTORY | FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY,
    }
}

pub fn open_base(path: &std::path::Path, access: Access) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .access_mode(folder_access(access))
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
        .map_err(|_| unsafe_path(path.to_path_buf()))
}

pub fn child_dir(dir: &File, name: &str, access: Access, create: bool) -> io::Result<Option<File>> {
    let wanted = if create { Access::Write } else { access };
    let disposition = if create { FILE_OPEN_IF } else { FILE_OPEN };
    match nt_open(
        dir,
        name,
        folder_access(wanted),
        disposition,
        FILE_DIRECTORY_FILE,
    ) {
        Ok(folder) => Ok(Some(folder)),
        Err(error) if !create && missing(&error) => Ok(None),
        Err(error)
            if matches!(
                error.raw_os_error(),
                Some(ERROR_DIRECTORY | ERROR_CANT_ACCESS_FILE | ERROR_STOPPED_ON_SYMLINK)
            ) =>
        {
            Err(unsafe_path(name.into()))
        }
        Err(error) => Err(error),
    }
}

pub fn child_file(dir: &File, name: &str, opening: Opening) -> io::Result<File> {
    let share = match opening {
        Opening::Hold => FILE_SHARE_READ,
        _ => FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
    };
    let (access, disposition, options) = match opening {
        Opening::Read => (FILE_GENERIC_READ, FILE_OPEN, 0),
        Opening::CreateNew => (
            FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE,
            FILE_CREATE,
            0,
        ),
        Opening::Lock => (FILE_GENERIC_READ | FILE_GENERIC_WRITE, FILE_OPEN_IF, 0),
        Opening::Hold => (
            FILE_GENERIC_WRITE | FILE_READ_ATTRIBUTES | DELETE,
            FILE_OPEN_IF,
            0,
        ),
    };
    nt_open_shared(
        dir,
        name,
        access,
        disposition,
        FILE_NON_DIRECTORY_FILE | options,
        share,
    )
}

pub fn child_entry(dir: &File, name: &str) -> io::Result<Entry> {
    match nt_open(dir, name, FILE_READ_ATTRIBUTES | SYNCHRONIZE, FILE_OPEN, 0) {
        Ok(file) => Ok(kind_of(&file.metadata()?)),
        Err(error) if missing(&error) => Ok(Entry::Missing),
        Err(error) => Err(error),
    }
}

pub fn list(dir: &File) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    let mut buffer = vec![0u64; 8192];
    let size = (buffer.len() * 8) as u32;
    let name_at = std::mem::offset_of!(FILE_FULL_DIR_INFO, FileName);
    let length_at = std::mem::offset_of!(FILE_FULL_DIR_INFO, FileNameLength);
    let mut class = FileFullDirectoryRestartInfo;
    loop {
        let base = buffer.as_mut_ptr() as *mut u8;
        if unsafe { GetFileInformationByHandleEx(handle(dir), class, base as *mut c_void, size) }
            == 0
        {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_NO_MORE_FILES) {
                return Ok(names);
            }
            return Err(error);
        }
        class = FileFullDirectoryInfo;
        let total = buffer.len() * 8;
        let mut offset = 0usize;
        loop {
            if offset
                .checked_add(name_at)
                .is_none_or(|header_end| header_end > total)
            {
                return Err(io::Error::other("directory entry runs past its buffer"));
            }
            let entry = unsafe { base.add(offset) };
            let next = unsafe { std::ptr::read_unaligned(entry as *const u32) } as usize;
            let length =
                unsafe { std::ptr::read_unaligned(entry.add(length_at) as *const u32) } as usize;
            if !length.is_multiple_of(2) || name_at + length > total - offset {
                return Err(io::Error::other("directory entry runs past its buffer"));
            }
            let mut wide = vec![0u16; length / 2];
            unsafe {
                std::ptr::copy_nonoverlapping(
                    entry.add(name_at),
                    wide.as_mut_ptr() as *mut u8,
                    length,
                )
            };
            if let Ok(name) = String::from_utf16(&wide) {
                if name != "." && name != ".." {
                    names.push(name);
                }
            }
            if next == 0 {
                break;
            }
            offset = offset
                .checked_add(next)
                .ok_or_else(|| io::Error::other("directory entry runs past its buffer"))?;
        }
    }
}

fn rename_buffer(dir: &File, to: &str, flags: u32) -> (Vec<u64>, u32) {
    let wide: Vec<u16> = to.encode_utf16().collect();
    let header = std::mem::offset_of!(FILE_RENAME_INFORMATION, FileName);
    let bytes = (header + wide.len() * 2).max(std::mem::size_of::<FILE_RENAME_INFORMATION>());
    let mut buffer = vec![0u64; (bytes + 2).div_ceil(8)];
    let base = buffer.as_mut_ptr() as *mut u8;
    let info = base as *mut FILE_RENAME_INFORMATION;
    unsafe {
        std::ptr::addr_of_mut!((*info).Anonymous)
            .cast::<u32>()
            .write(flags);
        std::ptr::addr_of_mut!((*info).RootDirectory).write(handle(dir));
        std::ptr::addr_of_mut!((*info).FileNameLength).write((wide.len() * 2) as u32);
        std::ptr::copy_nonoverlapping(wide.as_ptr() as *const u8, base.add(header), wide.len() * 2);
    }
    (buffer, bytes as u32)
}

fn set_information(file: &File, buffer: *const c_void, length: u32, class: i32) -> io::Result<()> {
    let mut status_block: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
    let status =
        unsafe { NtSetInformationFile(handle(file), &mut status_block, buffer, length, class) };
    if status < 0 {
        return Err(status_error(status));
    }
    Ok(())
}

pub fn rename(dir: &File, staged: &File, _from: &str, to: &str) -> io::Result<()> {
    let (posix, length) = rename_buffer(
        dir,
        to,
        FILE_RENAME_REPLACE_IF_EXISTS | FILE_RENAME_POSIX_SEMANTICS,
    );
    if set_information(
        staged,
        posix.as_ptr() as *const c_void,
        length,
        FileRenameInformationEx,
    )
    .is_ok()
    {
        return Ok(());
    }
    let (plain, length) = rename_buffer(dir, to, 1);
    set_information(
        staged,
        plain.as_ptr() as *const c_void,
        length,
        FileRenameInformation,
    )
}

pub fn remove_folder(dir: &File, name: &str) -> io::Result<()> {
    remove(dir, name)
}

pub fn move_entry(from: &File, name: &str, to: &File, to_name: &str) -> io::Result<()> {
    let moving = nt_open(
        from,
        name,
        DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
        FILE_OPEN,
        0,
    )?;
    if super::is_link(&moving.metadata()?) {
        return Err(unsafe_path(name.into()));
    }
    let (plain, length) = rename_buffer(to, to_name, 0);
    set_information(
        &moving,
        plain.as_ptr() as *const c_void,
        length,
        FileRenameInformation,
    )
}

pub fn held_open(dir: &File, name: &str) -> io::Result<bool> {
    match nt_open(
        dir,
        name,
        FILE_GENERIC_WRITE | DELETE,
        FILE_OPEN,
        FILE_NON_DIRECTORY_FILE,
    ) {
        Ok(_) => Ok(false),
        Err(error) if missing(&error) => Ok(false),
        Err(error) if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION) => Ok(true),
        Err(error) => Err(error),
    }
}

pub fn delete_when_closed(file: &File) -> io::Result<()> {
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
    let set = unsafe {
        SetFileInformationByHandle(
            handle(file),
            FileDispositionInfo,
            &disposition as *const _ as *const c_void,
            std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    };
    if set == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn free_space(path: &std::path::Path) -> io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut available = 0u64;
    if unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut available, null_mut(), null_mut()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(available)
}

pub fn remove(dir: &File, name: &str) -> io::Result<()> {
    let file = nt_open(
        dir,
        name,
        DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
        FILE_OPEN,
        0,
    )?;
    let posix = FILE_DISPOSITION_INFORMATION_EX {
        Flags: FILE_DISPOSITION_DELETE | FILE_DISPOSITION_POSIX_SEMANTICS,
    };
    let length = std::mem::size_of::<FILE_DISPOSITION_INFORMATION_EX>() as u32;
    if set_information(
        &file,
        &posix as *const _ as *const c_void,
        length,
        FileDispositionInformationEx,
    )
    .is_ok()
    {
        return Ok(());
    }
    let plain = FILE_DISPOSITION_INFO { DeleteFile: true };
    let removed = unsafe {
        SetFileInformationByHandle(
            handle(&file),
            FileDispositionInfo,
            &plain as *const _ as *const c_void,
            std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    };
    if removed == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
