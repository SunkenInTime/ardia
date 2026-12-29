use std::fs::File;
use std::io::{Error, ErrorKind, Result};
use std::path::Path;

pub enum Folder {}

fn unsupported() -> Error {
    Error::new(
        ErrorKind::Unsupported,
        "Folders opened beneath a held handle need Ardia on macOS or Linux for now.",
    )
}

impl Folder {
    pub fn open(path: &Path) -> Result<Folder> {
        let _ = path;
        Err(unsupported())
    }

    pub fn open_read_only(path: &Path) -> Result<Folder> {
        let _ = path;
        Err(unsupported())
    }

    pub fn open_chosen(path: &Path) -> Result<Folder> {
        let _ = path;
        Err(unsupported())
    }

    pub fn all_names(&self) -> Result<Vec<String>> {
        match *self {}
    }

    pub fn open_regular(&self, name: &str) -> Result<File> {
        let _ = name;
        match *self {}
    }

    pub fn id(&self) -> Result<String> {
        match *self {}
    }

    pub fn names(&self) -> Result<Vec<String>> {
        match *self {}
    }

    pub fn regular_modified(&self, name: &str) -> Result<Option<std::time::SystemTime>> {
        let _ = name;
        match *self {}
    }

    pub fn folder_at(&self, name: &str) -> Result<Folder> {
        let _ = name;
        match *self {}
    }

    pub fn read_path_bounded(&self, relative: &str, limit: usize) -> Result<Option<Vec<u8>>> {
        let _ = (relative, limit);
        match *self {}
    }

    pub fn regular_size(&self, name: &str) -> Result<Option<u64>> {
        let _ = name;
        match *self {}
    }

    pub fn rename(&self, from: &str, to: &str) -> Result<()> {
        let _ = (from, to);
        match *self {}
    }

    pub fn create_folder(&self, name: &str) -> Result<()> {
        let _ = name;
        match *self {}
    }

    pub fn remove_folder(&self, name: &str) -> Result<()> {
        let _ = name;
        match *self {}
    }

    pub fn remove(&self, name: &str) {
        let _ = name;
        match *self {}
    }

    pub fn append(&self, name: &str) -> Result<File> {
        let _ = name;
        match *self {}
    }

    pub fn read_bounded(&self, name: &str, limit: usize) -> Result<Option<Vec<u8>>> {
        let _ = (name, limit);
        match *self {}
    }

    pub fn replace(&self, name: &str, bytes: &[u8]) -> Result<()> {
        let _ = (name, bytes);
        match *self {}
    }

    pub fn path(&self) -> Result<std::path::PathBuf> {
        match *self {}
    }

    pub fn stamp(&self) -> Result<crate::fs_modes::EntryStamp> {
        match *self {}
    }

    pub fn entry_stamp(&self, name: &str) -> Result<Option<crate::fs_modes::EntryStamp>> {
        let _ = name;
        match *self {}
    }
}

pub fn file_path(file: &File) -> Result<std::path::PathBuf> {
    let _ = file;
    Err(unsupported())
}

pub fn file_stamp(file: &File) -> Result<crate::fs_modes::EntryStamp> {
    let _ = file;
    Err(unsupported())
}
