use super::Links;
use std::fs::{File, Metadata};
use std::path::Path;

#[cfg(windows)]
#[path = "windows.rs"]
mod windows;
#[cfg(windows)]
use windows::open_unlinked;
#[cfg(windows)]
pub use windows::opened_path;

#[cfg(not(any(unix, windows)))]
pub fn opened_path(_: &File) -> Option<std::path::PathBuf> {
    None
}

pub fn is_link_error(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::Other && error.raw_os_error().is_none()
}

pub(super) fn open(path: &Path, links: Links) -> std::io::Result<File> {
    match links {
        Links::Follow => File::open(path),
        Links::Refuse => open_unlinked(path),
    }
}

#[cfg(not(windows))]
fn open_unlinked(path: &Path) -> std::io::Result<File> {
    if std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(std::io::Error::other("the path is a link"));
    }
    File::open(path)
}

pub fn remove_if_unchanged(path: &Path, _opened: &Metadata) {
    let _ = std::fs::remove_file(path);
}
