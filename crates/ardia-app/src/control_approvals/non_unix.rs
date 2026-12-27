use std::fs::Metadata;

pub(super) type FileStamp = std::time::SystemTime;

pub(super) fn stamp_of(_meta: &Metadata) -> Option<FileStamp> {
    None
}

pub(super) fn private_file(meta: &Metadata) -> bool {
    meta.file_type().is_file()
}
