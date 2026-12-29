use std::path::PathBuf;

use super::{MockBrowserEngine, MockState};
use crate::reply::{Reply, Responder};

impl MockBrowserEngine {
    pub fn hold_chosen_files(&self) -> Responder<Vec<PathBuf>> {
        let (answer, reply) = Reply::channel();
        self.state.lock().held_files = Some(reply);
        answer
    }

    pub fn set_chosen_files(&self, paths: impl IntoIterator<Item = PathBuf>) {
        self.state.lock().chosen_files = paths.into_iter().collect();
    }
}

impl MockState {
    pub(super) fn answer_chosen_files(&mut self) -> Reply<Vec<PathBuf>> {
        self.held_files
            .take()
            .unwrap_or_else(|| Reply::ok(std::mem::take(&mut self.chosen_files)))
    }
}
