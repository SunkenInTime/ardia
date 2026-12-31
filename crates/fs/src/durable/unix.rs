use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub const NAME_FLUSH: super::NameFlush = super::NameFlush::Folder;

pub fn new_file(path: &Path, private: bool) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(if private { 0o600 } else { 0o666 })
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}

pub fn replace(staged: File, from: &Path, to: &Path) -> io::Result<io::Result<File>> {
    std::fs::rename(from, to).map(|()| Ok(staged))
}

#[cfg(target_vendor = "apple")]
pub fn flush_before_rename(file: &File) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    loop {
        if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_BARRIERFSYNC) } != -1 {
            return Ok(());
        }
        let problem = io::Error::last_os_error();
        match problem.raw_os_error() {
            Some(libc::EINTR) => {}
            Some(libc::ENOTSUP | libc::EINVAL | libc::ENOTTY) => return file.sync_all(),
            _ => return Err(problem),
        }
    }
}

#[cfg(not(target_vendor = "apple"))]
pub fn flush_before_rename(file: &File) -> io::Result<()> {
    file.sync_all()
}

pub fn sync_folder(folder: &Path) -> io::Result<()> {
    File::open(folder)?.sync_all()
}
