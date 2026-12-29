use crate::coordinator::AppCoordinator;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum AfterLaunch {
    #[default]
    ReloadRecentTabs,
    LeaveTabsUnloaded,
}

impl AppCoordinator {
    pub(crate) fn leave_tabs_unloaded(&self) {
        self.bridge.lock().lifecycle.after_launch = AfterLaunch::LeaveTabsUnloaded;
    }

    pub(super) fn leaves_tabs_unloaded(&self) -> bool {
        self.bridge.lock().lifecycle.after_launch == AfterLaunch::LeaveTabsUnloaded
    }
}
