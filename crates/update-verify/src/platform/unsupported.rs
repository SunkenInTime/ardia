use std::fs::{symlink_metadata, File};
use std::io;
use std::path::Path;

pub(super) fn open_without_following(path: &Path) -> io::Result<File> {
    if symlink_metadata(path)?.file_type().is_symlink() {
        return Err(io::Error::other("a symbolic link"));
    }
    File::open(path)
}
