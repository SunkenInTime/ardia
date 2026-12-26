use std::fs::{File, Metadata};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;

use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
};

use super::FileId;

pub(super) fn of(file: &File) -> Option<FileId> {
    let (volume, file) = crate::beneath::file_identity(file).ok()?;
    Some(FileId { volume, file })
}

pub(super) fn entry(path: &Path) -> std::io::Result<(Metadata, Option<FileId>)> {
    let opened = File::options()
        .access_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path);
    match opened.and_then(|file| Ok((file.metadata()?, of(&file)))) {
        Ok(found) => Ok(found),
        Err(_) => Ok((std::fs::symlink_metadata(path)?, None)),
    }
}

pub(super) fn target(path: &Path) -> std::io::Result<std::path::PathBuf> {
    std::fs::canonicalize(path)
}

#[cfg(any(test, feature = "test-hooks"))]
pub(super) fn times_at(at: std::time::SystemTime) -> std::fs::FileTimes {
    use std::os::windows::fs::FileTimesExt;
    std::fs::FileTimes::new().set_modified(at).set_created(at)
}
