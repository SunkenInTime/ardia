use std::fs::{DirEntry, Metadata, OpenOptions};
use std::io;
use std::path::Path;

use super::{RESERVED, os};
use crate::fs_modes::{NO_FOLLOW, NO_WAIT, OpenFlags, mode_of, set_mode};

pub(super) fn sorted_names(
    entries: impl IntoIterator<Item = io::Result<DirEntry>>,
) -> io::Result<Vec<String>> {
    let mut names = entries
        .into_iter()
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect::<io::Result<Vec<_>>>()?;
    names.sort();
    Ok(names)
}

pub(super) fn is_plain(folder: &Path, root: bool) -> bool {
    std::fs::read_dir(folder).is_ok_and(|entries| are_plain(entries, root))
}

pub(super) fn are_plain(
    entries: impl IntoIterator<Item = io::Result<DirEntry>>,
    root: bool,
) -> bool {
    entries
        .into_iter()
        .all(|entry| entry.is_ok_and(|entry| is_plain_entry(&entry, root)))
}

fn is_plain_entry(entry: &DirEntry, root: bool) -> bool {
    if root && RESERVED.contains(&entry.file_name().to_string_lossy().as_ref()) {
        return true;
    }
    let path = entry.path();
    let Ok(meta) = std::fs::symlink_metadata(&path) else {
        return false;
    };
    if meta.is_dir() {
        return is_plain(&path, false);
    }
    meta.is_file()
        && os::plain_mode(&meta)
        && OpenOptions::new()
            .read(true)
            .open_flags(NO_FOLLOW | NO_WAIT)
            .open(&path)
            .ok()
            .and_then(|file| os::link_count(&file))
            == Some(1)
}

pub(super) fn seal_keeping_root(root: &Path) -> bool {
    std::fs::symlink_metadata(root).is_ok_and(|meta| seal_inside(root, &meta))
}

fn seal_inside(path: &Path, meta: &Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return false;
    }
    !meta.is_dir() || std::fs::read_dir(path).is_ok_and(seal_all)
}

pub(super) fn seal_all(entries: impl IntoIterator<Item = io::Result<DirEntry>>) -> bool {
    entries
        .into_iter()
        .all(|entry| entry.is_ok_and(|entry| seal(&entry.path())))
}

fn seal(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    let mode = if meta.is_dir() || mode_of(&meta) & 0o111 != 0 {
        0o555
    } else {
        0o444
    };
    seal_inside(path, &meta) && set_mode(path, mode).is_ok()
}
