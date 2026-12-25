use serde_json::json;

use super::Client;
use crate::store;

const ENDED_DOC: &str = "telemetry-ended.json";

impl Client {
    pub(super) fn note_end(&self, at: i64) {
        let launched = self.saved.lock().number("lastLaunchAt");
        let note = json!({ "launchedAt": launched, "at": at }).to_string();
        let noted = self
            .gate
            .write(|| std::fs::write(self.dir.join(ENDED_DOC), note));
        if let Some(Err(problem)) = noted {
            log::warn!("the end of the session couldn't be noted: {problem}");
        }
    }

    pub(super) fn forget_noted_end(&self) {
        let forgotten = self
            .gate
            .write(|| std::fs::remove_file(self.dir.join(ENDED_DOC)));
        if let Some(Err(problem)) = forgotten {
            log::warn!("the last session's end note couldn't be removed: {problem}");
        }
    }

    pub(super) fn noted_end_of(&self, launched: Option<i64>) -> Option<i64> {
        let note = store::read_json(&self.dir.join(ENDED_DOC))?;
        let noted = note.get("launchedAt")?.as_i64()?;
        if launched == Some(noted) {
            note.get("at")?.as_i64()
        } else {
            None
        }
    }
}
