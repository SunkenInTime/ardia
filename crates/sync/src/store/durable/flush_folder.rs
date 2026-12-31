use std::io;
use std::path::Path;

use super::{full_flush_may_fall_back, full_fsync, not_supported};

pub(super) fn open_to_flush(path: &Path) -> io::Result<std::fs::File> {
    match std::fs::OpenOptions::new().write(true).open(path) {
        Err(problem) if problem.kind() == io::ErrorKind::PermissionDenied => {
            std::fs::File::open(path)
        }
        opened => opened,
    }
}

pub(super) fn flush_dir(dir: &Path) -> io::Result<()> {
    match std::fs::File::open(dir).and_then(|d| full_fsync(&d)) {
        Err(problem) if problem.raw_os_error().is_some_and(full_flush_may_fall_back) => {
            Err(not_supported())
        }
        other => other,
    }
}
