use std::io;
use std::path::Path;

use ardia_state::sync_engine::sync_core::is_tag;

pub(crate) fn nothing_there(problem: &io::Error) -> bool {
    use io::ErrorKind::{NotADirectory, NotFound};
    matches!(problem.kind(), NotFound | NotADirectory)
}

pub fn has_sync_data(folder: &Path) -> io::Result<bool> {
    match std::fs::read_dir(folder) {
        Ok(entries) => any_sync_data(entries),
        Err(problem) if nothing_there(&problem) => Ok(false),
        Err(problem) => Err(problem),
    }
}

pub(crate) fn any_sync_data(
    entries: impl IntoIterator<Item = io::Result<std::fs::DirEntry>>,
) -> io::Result<bool> {
    for entry in entries {
        if is_tag(&entry?.file_name().to_string_lossy()) {
            return Ok(true);
        }
    }
    Ok(false)
}
