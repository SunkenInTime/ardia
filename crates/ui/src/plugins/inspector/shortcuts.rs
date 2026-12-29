use std::sync::Arc;

use gpui::{Context, Window};

use super::PluginInspectorView;
use crate::host::{UiHost, UtilityWindowKind};
use crate::window::app_shortcuts::AppShortcuts;

impl AppShortcuts for PluginInspectorView {
    const WINDOW: UtilityWindowKind = UtilityWindowKind::PluginInspector;

    fn app(&self) -> Arc<dyn UiHost> {
        self.host.clone()
    }

    fn run_own(&mut self, id: &str, window: &mut Window, _: &mut Context<Self>) -> bool {
        let closes = matches!(id, "std:closeWindow:" | "closeTab");
        if closes {
            window.remove_window();
        }
        closes
    }
}
