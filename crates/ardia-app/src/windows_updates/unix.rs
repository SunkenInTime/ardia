use std::fs::{File, OpenOptions};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

pub(super) fn open_held(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}

pub(super) fn single_plain_file(file: &File) -> bool {
    file.metadata()
        .is_ok_and(|info| info.is_file() && info.nlink() == 1)
}

pub(super) fn open_folder_held(folder: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(folder)
}

pub(super) fn plain_folder(folder: &File) -> bool {
    folder.metadata().is_ok_and(|info| info.is_dir())
}

pub(super) fn child_of(folder: &File, file: &File, path: &Path) -> Option<PathBuf> {
    let same = |held: &File, at: &Path| {
        let (Ok(held), Ok(at)) = (held.metadata(), std::fs::symlink_metadata(at)) else {
            return false;
        };
        held.dev() == at.dev() && held.ino() == at.ino()
    };
    let parent = std::fs::canonicalize(path.parent()?).ok()?;
    (same(folder, &parent) && same(file, path)).then(|| path.to_path_buf())
}
