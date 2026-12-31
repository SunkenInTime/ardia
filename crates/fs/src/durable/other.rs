use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

pub const NAME_FLUSH: super::NameFlush = super::NameFlush::Folder;

pub fn new_file(path: &Path, _private: bool) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}

pub fn replace(staged: File, from: &Path, to: &Path) -> io::Result<io::Result<File>> {
    std::fs::rename(from, to).map(|()| Ok(staged))
}

pub fn flush_before_rename(file: &File) -> io::Result<()> {
    file.sync_all()
}

pub fn sync_folder(_folder: &Path) -> io::Result<()> {
    Ok(())
}
