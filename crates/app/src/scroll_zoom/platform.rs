use std::sync::Weak;

use crate::coordinator::AppCoordinator;
use crate::scroll_zoom::COORDINATOR;

pub fn install(coordinator_ref: Weak<AppCoordinator>) {
    COORDINATOR.bind(coordinator_ref);
}
