use std::any::Any;
use std::sync::Arc;

use crate::cli::LaunchConfig;
use crate::coordinator::AppCoordinator;
use crate::hosted_desktop::StopBy;

pub(crate) const ENGINE_READS_ENV_DATA_DIR: bool = cfg!(windows);

pub(crate) fn remember_own_executable() {}

pub(crate) fn sync_native_messaging(_: &LaunchConfig) -> Option<StopBy> {
    None
}

pub(crate) fn save_before_the_session_ends(_: &Arc<AppCoordinator>) -> Option<Box<dyn Any>> {
    None
}
