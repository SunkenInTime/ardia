use std::fs::{File, Metadata};
use std::io;
use std::path::PathBuf;

pub(crate) fn reparse_point(_meta: &Metadata) -> bool {
    false
}

pub(crate) fn names_a_stream(_name: &str) -> bool {
    false
}

pub(crate) fn held_by_another_process(_error: &io::Error) -> bool {
    false
}

pub(crate) fn disk_full(_error: &io::Error) -> bool {
    false
}

#[cfg(target_os = "macos")]
pub fn final_path(file: &File) -> io::Result<PathBuf> {
    use std::ffi::CStr;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::io::AsRawFd;
    let mut buffer = vec![0 as libc::c_char; libc::PATH_MAX as usize + 1];
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, buffer.as_mut_ptr()) } == -1 {
        return Err(io::Error::last_os_error());
    }
    let text = unsafe { CStr::from_ptr(buffer.as_ptr()) };
    Ok(PathBuf::from(std::ffi::OsStr::from_bytes(text.to_bytes())))
}

#[cfg(not(target_os = "macos"))]
pub fn final_path(file: &File) -> io::Result<PathBuf> {
    use std::os::unix::io::AsRawFd;
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

pub(crate) fn link_count(file: &File) -> io::Result<u64> {
    use std::os::unix::fs::MetadataExt;
    Ok(file.metadata()?.nlink())
}
