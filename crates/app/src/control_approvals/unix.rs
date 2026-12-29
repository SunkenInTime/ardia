use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct FileStamp {
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
    uid: u32,
    mode: u32,
}

pub(super) fn stamp_of(meta: &Metadata) -> Option<FileStamp> {
    Some(FileStamp {
        device: meta.dev(),
        inode: meta.ino(),
        size: meta.size(),
        modified: (meta.mtime(), meta.mtime_nsec()),
        changed: (meta.ctime(), meta.ctime_nsec()),
        uid: meta.uid(),
        mode: meta.mode(),
    })
}

pub(super) fn private_file(meta: &Metadata) -> bool {
    let me = unsafe { libc::getuid() };
    meta.file_type().is_file() && meta.uid() == me && meta.mode() & 0o077 == 0
}
