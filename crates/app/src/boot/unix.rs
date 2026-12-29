use crate::cli::LaunchConfig;
use crate::instance::InstanceLock;

pub(super) fn retry_after_handoff(
    _: &LaunchConfig,
    _: i32,
) -> std::io::Result<Option<InstanceLock>> {
    Ok(None)
}
