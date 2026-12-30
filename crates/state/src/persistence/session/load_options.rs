use super::SessionData;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoadOptions {
    pub restore_session: Option<bool>,
    pub restore_tabs_unloaded: Option<bool>,
    pub leave_tabs_unloaded: bool,
    pub retired_defaults_wait_for_sync: bool,
    pub guard_took_session: bool,
}

impl LoadOptions {
    pub(super) fn apply_launch_choice(self, data: &mut SessionData) {
        if let Some(restore) = self.restore_session {
            data.settings.restore_session = restore;
        }
        if let Some(unloaded) = self.restore_tabs_unloaded {
            data.settings.restore_tabs_unloaded = unloaded;
        }
    }
}
