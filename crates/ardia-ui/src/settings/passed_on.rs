use gpui::Context;

use super::SettingsWindowView;
use crate::host::UtilityWindowKind;

impl SettingsWindowView {
    pub(super) fn pass_on(&self, id: &str, cx: &mut Context<Self>) {
        crate::window::app_shortcuts::pass_on(&self.host, UtilityWindowKind::Settings, id, cx);
    }
}
