use ardia_ui::UiHost;
use ardia_ui::plugins::model::{PluginRemoval, RemovalIdentity};
use futures::channel::oneshot;

use super::AppCoordinator;

impl AppCoordinator {
    pub(crate) fn remove_plugin_in_background(
        &self,
        name: &str,
        confirmed: &RemovalIdentity,
    ) -> oneshot::Receiver<PluginRemoval> {
        let removing = self
            .plugins_v3()
            .map(|manager| manager.remove_in_background(name, confirmed));
        let (tell, removal) = oneshot::channel();
        let weak = self.weak();
        self.spawn(async move {
            let removal = match removing {
                Some(removing) => removing.await.unwrap_or_else(|_| PluginRemoval {
                    reason: Some(crate::plugins::v3::NOT_REMOVED.into()),
                    ..PluginRemoval::default()
                }),
                None => PluginRemoval::default(),
            };
            if let Some(coordinator) = weak.upgrade() {
                coordinator
                    .signal
                    .emit(ardia_ui::host_data::HostTopics::PLUGINS);
            }
            let _ = tell.send(removal);
        });
        removal
    }

    pub(crate) fn remove_plugin_as_it_is(&self, name: &str) {
        let Some(identity) = self.plugin_removal_identity(name) else {
            return;
        };
        let removing = self.remove_plugin_in_background(name, &identity);
        self.spawn(async move {
            if removing.await.is_ok_and(|removal| removal.removed) {
                ardia_telemetry::counts::count("plugin_removals");
            }
        });
    }
}
