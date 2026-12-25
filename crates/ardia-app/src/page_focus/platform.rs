use ardia_state::WindowId;

use crate::coordinator::AppCoordinator;

pub(crate) fn window_behind_page(_: &AppCoordinator) -> Option<WindowId> {
    None
}

pub(crate) fn install(_: &AppCoordinator) {}
