use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use ardia_fs::beneath::Folder;
use ardia_fs::fs_modes::EntryKind;
use parking_lot::Mutex;

const READ_AGAIN_AFTER: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Snapshot([u64; 6]);

impl Snapshot {
    pub(super) fn of(folder: &Folder, name: &str) -> Option<Snapshot> {
        let found = folder.entry_stamp(name).ok().flatten()?;
        let [volume, id, id_end, length, seconds, nanos, ..] = found.stamp;
        (found.kind == EntryKind::File)
            .then_some(Snapshot([volume, id, id_end, length, seconds, nanos]))
    }
}

struct Rejection {
    snapshot: Snapshot,
    read_at: Instant,
}

#[derive(Default)]
pub(crate) struct InFolder(HashMap<String, Rejection>);

#[derive(Default)]
pub(crate) struct Rejected {
    folders: Mutex<HashMap<PathBuf, InFolder>>,
    #[cfg(test)]
    ahead: Mutex<Duration>,
}

impl Rejected {
    #[cfg(not(test))]
    pub(super) fn now(&self) -> Instant {
        Instant::now()
    }

    #[cfg(test)]
    pub(super) fn now(&self) -> Instant {
        Instant::now() + *self.ahead.lock()
    }

    pub(super) fn take(&self, folder: &Path) -> InFolder {
        self.folders.lock().remove(folder).unwrap_or_default()
    }

    pub(super) fn keep(&self, folder: PathBuf, rejected: InFolder) {
        if !rejected.0.is_empty() {
            self.folders.lock().insert(folder, rejected);
        }
    }

    #[cfg(test)]
    pub(super) fn pass(&self, time: Duration) {
        *self.ahead.lock() += time;
    }
}

impl InFolder {
    pub(super) fn unchanged(
        &mut self,
        id: &str,
        folder: &Folder,
        name: &str,
        now: Instant,
    ) -> Option<(Snapshot, Instant)> {
        let known = self.0.remove(id)?;
        let fresh = now.saturating_duration_since(known.read_at) < READ_AGAIN_AFTER;
        (fresh && Snapshot::of(folder, name) == Some(known.snapshot))
            .then_some((known.snapshot, known.read_at))
    }

    pub(super) fn add(&mut self, id: String, snapshot: Snapshot, read_at: Instant) {
        self.0.insert(id, Rejection { snapshot, read_at });
    }
}

pub(super) fn age_ms(modified: Option<SystemTime>) -> i64 {
    SystemTime::now()
        .duration_since(modified.unwrap_or_else(SystemTime::now))
        .map_or(0, |age| age.as_millis() as i64)
        .max(0)
}

#[cfg(test)]
#[path = "rejected_tests.rs"]
mod tests;
