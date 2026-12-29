use super::*;
use crate::persistence::session::{SESSION, SessionSource};

const RESTORED_COPY_SAVE_WAIT: Duration = Duration::from_secs(5);

impl BrowserStore {
    pub(super) fn save_a_restored_copy(&self, dir: &DataDir, report: &LoadReport) {
        let replaces_a_missing_session =
            matches!(report.source, SessionSource::Backup { .. }) && !dir.exists(SESSION);
        if replaces_a_missing_session {
            let dirty = Dirty {
                session: true,
                ..Dirty::default()
            };
            self.mark_dirty(dirty, Duration::ZERO);
            self.flush(RESTORED_COPY_SAVE_WAIT);
        }
    }
}
