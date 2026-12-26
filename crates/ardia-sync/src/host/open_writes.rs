use std::sync::mpsc::{Receiver, TryRecvError};

use ardia_state::ProfileId;
use parking_lot::Mutex;

const WRITES: [&str; 5] = [
    "ac_history_add",
    "ac_history_delete_urls",
    "ac_passwords_replace",
    "ac_passwords_remove_synced",
    "ac_extensions_sync_apply",
];

struct OpenWrite {
    profile: ProfileId,
    name: String,
    unanswered: Box<dyn Fn() -> bool + Send>,
}

#[derive(Default)]
pub struct OpenWrites(Mutex<Vec<OpenWrite>>);

impl OpenWrites {
    pub fn note<T: Send + 'static>(&self, profile: &ProfileId, name: &str, answer: Receiver<T>) {
        if WRITES.contains(&name) {
            self.0.lock().push(OpenWrite {
                profile: profile.clone(),
                name: name.to_owned(),
                unanswered: Box::new(move || matches!(answer.try_recv(), Err(TryRecvError::Empty))),
            });
        }
    }

    pub fn holds_back(&self, profile: &ProfileId, name: &str) -> bool {
        let kind = name.split('_').nth(1).unwrap_or_default();
        WRITES.contains(&name) && self.any(profile, kind)
    }

    pub fn any(&self, profile: &ProfileId, kind: &str) -> bool {
        let mut open = self.0.lock();
        open.retain(|write| (write.unanswered)());
        let name_start = format!("ac_{kind}_");
        open.iter()
            .any(|write| write.profile == *profile && write.name.starts_with(&name_start))
    }
}

#[cfg(test)]
#[path = "open_writes_tests.rs"]
mod tests;
