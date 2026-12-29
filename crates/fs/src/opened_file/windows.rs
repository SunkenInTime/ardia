use std::fs::{File, OpenOptions};
use std::io::{Error, Result};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
    GetFileInformationByHandle,
};

fn identity(file: &File) -> Result<(u32, u32, u32)> {
    let mut found = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle().cast(), &mut found) } == 0 {
        return Err(Error::last_os_error());
    }
    Ok((
        found.dwVolumeSerialNumber,
        found.nFileIndexHigh,
        found.nFileIndexLow,
    ))
}

pub(super) fn open_unlinked(path: &Path) -> Result<File> {
    let named = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let meta = named.metadata()?;
    if meta.file_type().is_symlink() {
        return Err(Error::other("the path is a link"));
    }
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
        return Ok(named);
    }
    let opened = File::open(path)?;
    if identity(&opened)? == identity(&named)? {
        Ok(opened)
    } else {
        Err(Error::other("the path became a link"))
    }
}

#[test]
fn a_link_is_refused_by_the_handle_that_would_read_it() {
    let folder = tempfile::tempdir().unwrap();
    let (file, link) = (folder.path().join("file"), folder.path().join("link"));
    std::fs::write(&file, b"text").unwrap();
    let mut read = Vec::new();
    std::io::Read::read_to_end(&mut open_unlinked(&file).unwrap(), &mut read).unwrap();
    assert_eq!(read, b"text");
    assert!(open_unlinked(&folder.path().join("none")).is_err());
    if std::os::windows::fs::symlink_file(&file, &link).is_ok() {
        assert!(super::is_link_error(&open_unlinked(&link).unwrap_err()));
        assert_ne!(
            identity(&File::open(&file).unwrap()).unwrap(),
            identity(&File::open(std::env::current_exe().unwrap()).unwrap()).unwrap()
        );
    }
}

pub fn opened_path(file: &File) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFinalPathNameByHandleW(
            file: *mut std::ffi::c_void,
            path: *mut u16,
            capacity: u32,
            flags: u32,
        ) -> u32;
    }
    let handle = file.as_raw_handle();
    let mut buffer = vec![0u16; 512];
    loop {
        let written = unsafe {
            GetFinalPathNameByHandleW(handle, buffer.as_mut_ptr(), buffer.len() as u32, 0)
        };
        if written == 0 {
            return None;
        }
        let written = written as usize;
        if written < buffer.len() {
            return Some(PathBuf::from(std::ffi::OsString::from_wide(
                &buffer[..written],
            )));
        }
        if written > 65_536 {
            return None;
        }
        buffer.resize(written + 1, 0);
    }
}
