use std::path::Path;
use std::sync::Arc;

use super::super::SyncEngine;
use super::super::store::{
    CommitError, Durable, HeadId, OpenError, StoreHandle, SyncStore, share_recovered,
};
use super::{Based, Writer};

impl SyncEngine {
    pub(crate) fn store_in_use(&self) -> Option<StoreHandle> {
        self.store.lock().clone()
    }

    pub(crate) fn ready_for_setup(&self, writer: &mut Writer) -> Result<bool, String> {
        let recovering = writer.ready_for_setup(&self.data_dir, self.fs.clone())?;
        if recovering {
            *self.store.lock() = writer.handle().cloned();
        }
        Ok(recovering)
    }

    pub(crate) fn setup_made(
        &self,
        writer: &mut Writer,
        recovering: bool,
        made: Result<HeadId, CommitError>,
    ) -> Result<HeadId, CommitError> {
        let made = writer.regenerated(made);
        if recovering {
            *self.store.lock() = writer.handle().cloned();
            if let Some(store) = writer.handle() {
                share_recovered(&self.data_dir, store);
            }
        }
        made
    }
}

impl Writer {
    pub fn problem(&self) -> Option<String> {
        self.problem.as_ref().map(ToString::to_string)
    }

    pub fn ready_for_setup(
        &mut self,
        data_dir: &Path,
        fs: Arc<dyn Durable>,
    ) -> Result<bool, String> {
        self.consent_from(ardia_telemetry::counts::consent_in_scope());
        if !matches!(self.problem, Some(OpenError::Oversized(_))) {
            return Ok(false);
        }
        let store =
            SyncStore::open_past_oversized(data_dir, fs).map_err(|problem| problem.to_string())?;
        self.at = store.head().id;
        self.based_on = Based::of(store.head());
        self.store = Some(Arc::new(parking_lot::Mutex::new(store)));
        Ok(true)
    }

    pub(super) fn settle_past_oversized(&mut self, saved: bool) {
        if !matches!(self.problem, Some(OpenError::Oversized(_))) {
            return;
        }
        if saved {
            self.problem = None;
        } else if let Some(store) = self.store.take() {
            store.lock().close();
        }
    }
}

#[cfg(test)]
#[path = "past_oversized_tests.rs"]
mod tests;
