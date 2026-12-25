use std::fs::Metadata;
use std::time::{Duration, SystemTime};

pub const FILE_TIME_STEP: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug)]
pub struct AskedAt(SystemTime);

impl AskedAt {
    pub fn now() -> Self {
        #[cfg(any(test, feature = "test-hooks"))]
        if let Some(set) = clock::time() {
            return Self(set);
        }
        Self(SystemTime::now())
    }

    pub fn sees_every_later_change_to(self, meta: &Metadata) -> bool {
        self.sees_every_change_after(newest_time(meta))
    }

    pub fn sees_every_change_after(self, newest: Option<SystemTime>) -> bool {
        newest.is_some_and(|newest| {
            self.0
                .duration_since(newest)
                .is_ok_and(|age| age >= FILE_TIME_STEP)
        })
    }
}

#[cfg(unix)]
fn newest_time(meta: &Metadata) -> Option<SystemTime> {
    use std::os::unix::fs::MetadataExt;
    newest_of(
        (meta.mtime(), meta.mtime_nsec()),
        (meta.ctime(), meta.ctime_nsec()),
    )
}

#[cfg(unix)]
pub(crate) fn newest_of(modified: (i64, i64), changed: (i64, i64)) -> Option<SystemTime> {
    let (seconds, nanos) = modified.max(changed);
    let since = Duration::new(u64::try_from(seconds).ok()?, u32::try_from(nanos).ok()?);
    SystemTime::UNIX_EPOCH.checked_add(since)
}

#[cfg(windows)]
pub(crate) fn newest_of(meta: &Metadata, change_time: i64) -> Option<SystemTime> {
    const TICKS_A_SECOND: u64 = 10_000_000;
    const SECONDS_FROM_1601_TO_1970: u64 = 11_644_473_600;
    let ticks = u64::try_from(change_time).ok()?;
    let since = Duration::new(
        (ticks / TICKS_A_SECOND).checked_sub(SECONDS_FROM_1601_TO_1970)?,
        (ticks % TICKS_A_SECOND) as u32 * 100,
    );
    let changed = SystemTime::UNIX_EPOCH.checked_add(since)?;
    Some(newest_time(meta)?.max(changed))
}

#[cfg(not(unix))]
fn newest_time(meta: &Metadata) -> Option<SystemTime> {
    meta.modified().ok()
}

#[cfg(any(test, feature = "test-hooks"))]
pub mod clock {
    use std::cell::Cell;
    use std::path::Path;
    use std::time::{Duration, SystemTime};

    thread_local! {
        static TIME: Cell<Option<SystemTime>> = const { Cell::new(None) };
    }

    pub(super) fn time() -> Option<SystemTime> {
        TIME.get()
    }

    pub fn after_the_last_change<T>(path: &Path, by: Duration, run: impl FnOnce() -> T) -> T {
        let meta = std::fs::metadata(path).unwrap();
        let newest = super::newest_time(&meta).unwrap();
        let before = TIME.replace(Some(newest + by));
        let out = run();
        TIME.set(before);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_settles_two_seconds_after_its_newest_time() {
        let newest = SystemTime::UNIX_EPOCH + Duration::new(1_000, 500);
        let settled =
            |after: Duration| AskedAt(newest + after).sees_every_change_after(Some(newest));
        assert!(settled(FILE_TIME_STEP));
        assert!(settled(FILE_TIME_STEP * 100));
        assert!(!settled(FILE_TIME_STEP - Duration::from_nanos(100)));
        assert!(!settled(Duration::ZERO));
        assert!(!AskedAt(SystemTime::UNIX_EPOCH).sees_every_change_after(Some(newest)));
        assert!(!AskedAt(newest).sees_every_change_after(None));
    }

    #[test]
    fn a_stamp_knows_a_change_that_an_old_modified_time_hides() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        std::fs::write(&path, "one").unwrap();
        let file = std::fs::File::options()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        let written = file.metadata().unwrap().modified().unwrap();
        file.set_modified(written - FILE_TIME_STEP * 100).unwrap();
        let changed_at = crate::beneath::file_stamp(&file).unwrap().changed_at;
        assert!(changed_at.is_some_and(|at| at > written - FILE_TIME_STEP));
        assert!(!AskedAt(written).sees_every_change_after(changed_at));
        assert!(AskedAt(written + FILE_TIME_STEP * 100).sees_every_change_after(changed_at));
    }

    #[test]
    fn a_file_with_an_old_modified_time_that_just_changed_is_not_settled() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        std::fs::write(&path, "one").unwrap();
        let written = std::fs::metadata(&path).unwrap().modified().unwrap();
        let settled = || {
            let meta = std::fs::metadata(&path).unwrap();
            AskedAt::now().sees_every_later_change_to(&meta)
        };
        let settled_after = |by| clock::after_the_last_change(&path, by, settled);
        assert!(!settled_after(Duration::ZERO));
        assert!(settled_after(FILE_TIME_STEP));
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(written - FILE_TIME_STEP * 100).unwrap();
        let meta = std::fs::metadata(&path).unwrap();
        assert_eq!(
            AskedAt(written).sees_every_later_change_to(&meta),
            cfg!(not(unix)),
            "its change time is newer"
        );
    }
}
