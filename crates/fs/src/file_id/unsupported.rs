use std::fs::{File, Metadata};
use std::path::Path;

use super::FileId;

pub(super) fn of(_: &File) -> Option<FileId> {
    None
}

pub(super) fn entry(path: &Path) -> std::io::Result<(Metadata, Option<FileId>)> {
    Ok((std::fs::symlink_metadata(path)?, None))
}

pub(super) fn target(path: &Path) -> std::io::Result<std::path::PathBuf> {
    std::fs::canonicalize(path)
}

#[cfg(any(test, feature = "test-hooks"))]
pub(super) fn times_at(at: std::time::SystemTime) -> std::fs::FileTimes {
    std::fs::FileTimes::new().set_modified(at)
}
