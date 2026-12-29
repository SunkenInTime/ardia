use std::fs::Metadata;
use std::time::{Duration, SystemTime};

pub(super) fn newest_time(meta: &Metadata) -> Option<SystemTime> {
    use std::os::unix::fs::MetadataExt;
    newest_of(
        (meta.mtime(), meta.mtime_nsec()),
        (meta.ctime(), meta.ctime_nsec()),
    )
}

pub(crate) fn newest_of(modified: (i64, i64), changed: (i64, i64)) -> Option<SystemTime> {
    let (seconds, nanos) = modified.max(changed);
    let since = Duration::new(u64::try_from(seconds).ok()?, u32::try_from(nanos).ok()?);
    SystemTime::UNIX_EPOCH.checked_add(since)
}
