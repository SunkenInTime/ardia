use std::sync::Arc;

use gpui::{Context, Window};

use super::ImportWindowView;
use crate::host::{UiHost, UtilityWindowKind};
use crate::window::app_shortcuts::AppShortcuts;

impl AppShortcuts for ImportWindowView {
    const WINDOW: UtilityWindowKind = UtilityWindowKind::Import;

    fn app(&self) -> Arc<dyn UiHost> {
        self.host.clone()
    }

    fn run_own(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let own = id.starts_with("import:") || matches!(id, "std:closeWindow:" | "closeTab");
        if own {
            self.handle_command(id, window, cx);
        }
        own
    }
}
