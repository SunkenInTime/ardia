use std::path::Path;
use std::time::SystemTime;

use ardia_fs::settled_times::AskedAt;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Stamp {
    pub(super) seen: Option<(SystemTime, u64)>,
    pub(super) settled: bool,
}

impl Stamp {
    pub(super) const UNREAD: Stamp = Stamp {
        seen: Some((SystemTime::UNIX_EPOCH, u64::MAX)),
        settled: false,
    };

    pub(super) fn of(path: &Path) -> Self {
        let asked_at = AskedAt::now();
        let Ok(meta) = std::fs::metadata(path) else {
            return Self {
                seen: None,
                settled: true,
            };
        };
        Self {
            seen: meta.modified().ok().map(|at| (at, meta.len())),
            settled: asked_at.sees_every_later_change_to(&meta),
        }
    }

    pub(super) fn still_holds(self, now: Stamp) -> bool {
        self.settled && self.seen == now.seen
    }
}
