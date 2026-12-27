use super::{AppCoordinator, ControlError};

use crate::platform::ipc_launch as launch;
#[cfg(any(windows, test))]
mod first_instance;
#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub(super) use first_instance::claim_first_instance;
pub(super) use launch::refuses_launch_only;
#[cfg(windows)]
pub(super) use windows::read_devtools_endpoint;

#[cfg(not(windows))]
pub(super) fn read_devtools_endpoint(
    app: &AppCoordinator,
    connection: u64,
    done: impl FnOnce(Result<serde_json::Value, ControlError>) + Send + 'static,
) {
    app.read_devtools_endpoint_for_connection(connection, crate::request_ticket::current(), done);
}
