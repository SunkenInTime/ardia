use std::fs::Metadata;
use std::time::SystemTime;

pub(super) fn newest_time(meta: &Metadata) -> Option<SystemTime> {
    meta.modified().ok()
}
