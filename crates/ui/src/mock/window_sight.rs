use crate::host_data::HostTopics;
use crate::window::lost_screen::{Sighting, WindowSight};

use super::MockUiHost;

impl MockUiHost {
    pub fn set_window_sight(&self, sight: WindowSight) {
        self.recorded.lock().window_sight.sight = sight;
    }

    pub fn window_sights_asked(&self) -> usize {
        self.recorded.lock().window_sights_asked
    }

    pub fn switch_space(&self, sight: WindowSight) {
        self.recorded.lock().window_sight.space_switches += 1;
        self.set_window_sight(sight);
        self.signal.emit(HostTopics::MENU_BAR);
    }

    pub(super) fn look_at_window(&self) -> Sighting {
        let mut recorded = self.recorded.lock();
        recorded.window_sights_asked += 1;
        recorded.window_sight
    }
}
