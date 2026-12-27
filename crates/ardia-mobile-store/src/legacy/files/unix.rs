use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;

pub(super) fn identity(meta: &Metadata) -> u64 {
    meta.ino()
}
