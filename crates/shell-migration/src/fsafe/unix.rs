use std::ffi::{CStr, CString};
use std::fs::File;
use std::io;
use std::os::unix::io::{AsRawFd, FromRawFd};

use super::{unsafe_path, Access, Entry, Opening};

pub struct HeldLock {
    file: File,
    dir: File,
    name: String,
}

impl HeldLock {
    pub(super) fn new(file: File, dir: &File, name: &str) -> io::Result<HeldLock> {
        Ok(HeldLock {
            file,
            dir: dir.try_clone()?,
            name: name.to_string(),
        })
    }
}

impl Drop for HeldLock {
    fn drop(&mut self) {
        let _ = delete_when_closed(&self.file);
        let _ = remove(&self.dir, &self.name);
    }
}

fn c_name(name: &str) -> io::Result<CString> {
    CString::new(name).map_err(|_| unsafe_path(name.into()))
}

pub fn open_base(path: &std::path::Path, _access: Access) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY | libc::O_CLOEXEC)
        .open(path)
        .map_err(|_| unsafe_path(path.to_path_buf()))
}

pub fn child_dir(
    dir: &File,
    name: &str,
    _access: Access,
    create: bool,
) -> io::Result<Option<File>> {
    let c = c_name(name)?;
    for _ in 0..2 {
        let fd = unsafe {
            libc::openat(
                dir.as_raw_fd(),
                c.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if fd >= 0 {
            return Ok(Some(unsafe { File::from_raw_fd(fd) }));
        }
        let error = io::Error::last_os_error();
        match error.raw_os_error() {
            Some(libc::ENOENT) if create => {
                if unsafe { libc::mkdirat(dir.as_raw_fd(), c.as_ptr(), 0o700) } != 0 {
                    let made = io::Error::last_os_error();
                    if made.raw_os_error() != Some(libc::EEXIST) {
                        return Err(made);
                    }
                }
            }
            Some(libc::ENOENT) => return Ok(None),
            Some(libc::ELOOP) | Some(libc::ENOTDIR) => return Err(unsafe_path(name.into())),
            _ => return Err(error),
        }
    }
    Err(unsafe_path(name.into()))
}

pub fn child_file(dir: &File, name: &str, opening: Opening) -> io::Result<File> {
    let c = c_name(name)?;
    let flags = libc::O_NOFOLLOW
        | libc::O_CLOEXEC
        | match opening {
            Opening::Read => libc::O_RDONLY | libc::O_NONBLOCK,
            Opening::CreateNew => libc::O_RDWR | libc::O_CREAT | libc::O_EXCL,
            Opening::Lock | Opening::Hold => libc::O_RDWR | libc::O_CREAT,
        };
    let fd = unsafe { libc::openat(dir.as_raw_fd(), c.as_ptr(), flags, 0o600 as libc::c_uint) };
    if fd < 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ELOOP) {
            return Err(unsafe_path(name.into()));
        }
        return Err(error);
    }
    Ok(unsafe { File::from_raw_fd(fd) })
}

pub fn child_entry(dir: &File, name: &str) -> io::Result<Entry> {
    let c = c_name(name)?;
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe {
        libc::fstatat(
            dir.as_raw_fd(),
            c.as_ptr(),
            &mut stat,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } != 0
    {
        let error = io::Error::last_os_error();
        return if error.raw_os_error() == Some(libc::ENOENT) {
            Ok(Entry::Missing)
        } else {
            Err(error)
        };
    }
    Ok(match stat.st_mode & libc::S_IFMT {
        libc::S_IFLNK => Entry::Link,
        libc::S_IFDIR => Entry::Directory,
        libc::S_IFREG => Entry::File,
        _ => Entry::Other,
    })
}

pub fn list(dir: &File) -> io::Result<Vec<String>> {
    let fd = unsafe { libc::dup(dir.as_raw_fd()) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let stream = unsafe { libc::fdopendir(fd) };
    if stream.is_null() {
        let error = io::Error::last_os_error();
        unsafe { libc::close(fd) };
        return Err(error);
    }
    unsafe { libc::rewinddir(stream) };
    let mut names = Vec::new();
    loop {
        unsafe { *errno() = 0 };
        let entry = unsafe { libc::readdir(stream) };
        if entry.is_null() {
            let code = unsafe { *errno() };
            unsafe { libc::closedir(stream) };
            if code != 0 {
                return Err(io::Error::from_raw_os_error(code));
            }
            return Ok(names);
        }
        let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) };
        if let Ok(name) = name.to_str() {
            if name != "." && name != ".." {
                names.push(name.to_string());
            }
        }
    }
}

#[cfg(target_os = "macos")]
unsafe fn errno() -> *mut libc::c_int {
    unsafe { libc::__error() }
}

#[cfg(not(target_os = "macos"))]
unsafe fn errno() -> *mut libc::c_int {
    unsafe { libc::__errno_location() }
}

pub fn rename(dir: &File, _staged: &File, from: &str, to: &str) -> io::Result<()> {
    let (from, to) = (c_name(from)?, c_name(to)?);
    if unsafe { libc::renameat(dir.as_raw_fd(), from.as_ptr(), dir.as_raw_fd(), to.as_ptr()) } != 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn remove(dir: &File, name: &str) -> io::Result<()> {
    let c = c_name(name)?;
    if unsafe { libc::unlinkat(dir.as_raw_fd(), c.as_ptr(), 0) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn remove_folder(dir: &File, name: &str) -> io::Result<()> {
    let c = c_name(name)?;
    if unsafe { libc::unlinkat(dir.as_raw_fd(), c.as_ptr(), libc::AT_REMOVEDIR) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn move_entry(from: &File, name: &str, to: &File, to_name: &str) -> io::Result<()> {
    let (name, to_name) = (c_name(name)?, c_name(to_name)?);
    if unsafe {
        rename_no_replace(
            from.as_raw_fd(),
            name.as_ptr(),
            to.as_raw_fd(),
            to_name.as_ptr(),
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
unsafe fn rename_no_replace(
    from: libc::c_int,
    name: *const libc::c_char,
    to: libc::c_int,
    to_name: *const libc::c_char,
) -> libc::c_int {
    unsafe { libc::renameatx_np(from, name, to, to_name, libc::RENAME_EXCL) }
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
unsafe fn rename_no_replace(
    from: libc::c_int,
    name: *const libc::c_char,
    to: libc::c_int,
    to_name: *const libc::c_char,
) -> libc::c_int {
    unsafe { libc::renameat2(from, name, to, to_name, libc::RENAME_NOREPLACE) }
}

#[cfg(not(any(target_os = "macos", all(target_os = "linux", target_env = "gnu"))))]
unsafe fn rename_no_replace(
    from: libc::c_int,
    name: *const libc::c_char,
    to: libc::c_int,
    to_name: *const libc::c_char,
) -> libc::c_int {
    unsafe { libc::renameat(from, name, to, to_name) }
}

pub fn held_open(dir: &File, name: &str) -> io::Result<bool> {
    Ok(!matches!(child_entry(dir, name)?, Entry::Missing))
}

pub fn delete_when_closed(_file: &File) -> io::Result<()> {
    Ok(())
}

pub fn free_space(path: &std::path::Path) -> io::Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c =
        CString::new(path.as_os_str().as_bytes()).map_err(|_| unsafe_path(path.to_path_buf()))?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut stat) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
}
