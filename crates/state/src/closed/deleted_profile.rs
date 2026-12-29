use super::ClosedWindow;
use crate::ids::ProfileId;
use crate::tabs::TabSnapshot;

impl ClosedWindow {
    pub fn without_profile(&self, profile: &ProfileId) -> Option<ClosedWindow> {
        let showed_it = self.window.profile_id.as_ref() == Some(profile);
        if self.tabs.is_empty() {
            return (!showed_it).then(|| self.clone());
        }
        let mut left = self.keeping(|tab| tab.profile_id != *profile)?;
        if showed_it {
            left.window.profile_id = left.profile_shown_last();
            left.active_pin = None;
        }
        Some(left)
    }

    fn profile_shown_last(&self) -> Option<ProfileId> {
        let shown = |tab: &TabSnapshot| {
            let left_at = self.window.profiles_left_at.get(&tab.profile_id);
            (!tab.url.is_empty(), left_at.copied())
        };
        let tabs = self.tabs.iter().rev().map(|tab| &tab.snapshot);
        tabs.max_by_key(|tab| shown(tab))
            .map(|tab| tab.profile_id.clone())
    }
}
