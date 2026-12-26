use futures::channel::oneshot;

use super::MockUiHost;
use crate::plugins::model::{PluginRemoval, RemovalIdentity};

pub(super) type HeldRemoval = oneshot::Receiver<PluginRemoval>;
pub(super) type Identity = RemovalIdentity;

impl MockUiHost {
    pub fn hold_plugin_removal(&self) -> oneshot::Sender<PluginRemoval> {
        let (tell, removal) = oneshot::channel();
        self.recorded.lock().plugin_removal = Some(removal);
        tell
    }

    pub(super) fn held_removal_identity(&self, name: &str) -> Option<RemovalIdentity> {
        let recorded = self.recorded.lock();
        recorded.plugin_removal.as_ref().map(|_| RemovalIdentity {
            official: true,
            folder_id: name.to_owned(),
        })
    }

    pub(super) fn take_held_removal(&self) -> HeldRemoval {
        self.recorded
            .lock()
            .plugin_removal
            .take()
            .unwrap_or_else(|| oneshot::channel().1)
    }

    pub(super) fn rows_of_plugin_details(&self) -> Vec<crate::host::PluginRow> {
        self.recorded
            .lock()
            .plugin_details
            .iter()
            .map(|detail| crate::host::PluginRow {
                name: detail.name.clone(),
                active: detail.active,
                problems: detail.problems.clone(),
            })
            .collect()
    }

    pub fn set_plugin_details(&self, details: Vec<crate::host::PluginDetail>) {
        self.recorded.lock().plugin_details = details;
    }

    pub fn set_plugin_programs(&self, programs: Vec<crate::plugins::model::PluginPrograms>) {
        self.recorded.lock().plugin_programs = programs;
    }

    pub fn set_access_disclosures(
        &self,
        disclosures: Vec<crate::plugins::disclosure::AccessDisclosure>,
    ) {
        self.recorded.lock().access_disclosures = disclosures;
    }

    pub fn set_official_plugins(
        &self,
        plugins: Option<Vec<crate::host::OfficialPlugin>>,
        failure: Option<String>,
    ) {
        {
            let mut recorded = self.recorded.lock();
            recorded.official_plugins = plugins;
            recorded.official_failure = failure;
        }
        self.signal.emit(crate::host_data::HostTopics::PLUGINS);
    }

    pub fn official_plugins_calls(&self) -> usize {
        self.recorded.lock().official_plugins_calls
    }

    pub fn reset_official_plugins_calls(&self) {
        self.recorded.lock().official_plugins_calls = 0;
    }
}
