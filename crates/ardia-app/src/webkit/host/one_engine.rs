use ardia_engine::{EngineBackend, EngineWindowId};
use ardia_state::WindowId;

use crate::coordinator::AppCoordinator;

pub(crate) fn second_engine_ready(_: EngineBackend) -> bool {
    false
}

impl AppCoordinator {
    pub(crate) fn place_webkit_pages(&self, _: &WindowId, _: EngineWindowId) {}
}
