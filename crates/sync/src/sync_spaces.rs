use std::sync::Arc;

use state::store::now_ms;
use state::sync::SyncDoc;
use state::sync_engine::scope::TransportError;
use state::{BrowserState, ProfileId};
use sync_protocol::spaces::SPACES_SCOPE;

use crate::adapters::{self, CycleView};
use crate::sync_folder::SyncFolder;
use crate::{Inner, SyncEngine};

impl SyncEngine {
    pub fn was_synced(&self, profile: &ProfileId) -> bool {
        adapters::spaces::was_synced(&self.doc.lock(), profile)
    }

    pub(crate) fn copied_from_elsewhere(&self) -> bool {
        let inner = self.inner.lock();
        let doc = inner.doc.lock();
        adapters::spaces::copied_from_elsewhere(&doc, &self.details.machine)
    }

    pub(crate) fn note_spaces(&self, doc: &mut SyncDoc, state: &BrowserState, setup: &str) {
        adapters::spaces::note_spaces(doc, state, &self.details.machine, setup, now_ms());
    }

    pub(crate) fn sync_spaces(
        &self,
        inner: &mut Inner,
        vault: &SyncFolder,
        device: &str,
        view: &Arc<CycleView>,
    ) -> Result<u64, TransportError> {
        loop {
            let log = adapters::spaces::log_of_this_launch(
                &mut inner.doc.lock(),
                &mut inner.scopes,
                &mut self.memory.lock(),
            );
            let cx = self.context(inner, device, Some(view));
            let adapter = adapters::spaces::ComputerSpacesAdapter::new(&cx);
            let list: &mut [Box<dyn state::sync_engine::Adapter>] = &mut [Box::new(adapter)];
            let pending = self.sync_one(inner, SPACES_SCOPE, vault, &log, list, Some(view))?;
            if !adapters::spaces::became_another_computer(&mut inner.doc.lock(), &inner.scopes) {
                return Ok(pending);
            }
        }
    }
}
