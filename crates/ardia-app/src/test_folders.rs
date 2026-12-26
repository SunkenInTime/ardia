use std::fs::DirBuilder;
use std::io;
use std::path::Path;

use ardia_fs::fs_modes::{UnixMode as _, set_mode};

pub(crate) fn tempdir() -> io::Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    set_mode(dir.path(), 0o700)?;
    Ok(dir)
}

pub(crate) fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
    DirBuilder::new()
        .recursive(true)
        .unix_mode(0o755)
        .create(path)
}
