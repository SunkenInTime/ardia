use std::fs::{File, Metadata};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use super::FileId;

fn id(meta: &Metadata) -> FileId {
    FileId {
        volume: meta.dev(),
        file: u128::from(meta.ino()),
    }
}

pub(super) fn of(file: &File) -> Option<FileId> {
    file.metadata().ok().as_ref().map(id)
}

pub(super) fn entry(path: &Path) -> std::io::Result<(Metadata, Option<FileId>)> {
    let meta = std::fs::symlink_metadata(path)?;
    let id = id(&meta);
    Ok((meta, Some(id)))
}

pub(super) fn target(path: &Path) -> std::io::Result<FileId> {
    std::fs::metadata(path).map(|meta| id(&meta))
}

#[cfg(any(test, feature = "test-hooks"))]
pub(super) fn times_at(at: std::time::SystemTime) -> std::fs::FileTimes {
    std::fs::FileTimes::new().set_modified(at)
}
