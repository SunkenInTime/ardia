#[cfg(any(test, windows))]
pub(crate) mod hydration;
#[cfg(unix)]
mod unix;

pub use crate::platform::vault_cloud::*;
#[cfg(unix)]
pub(crate) use unix::temporary_folder;
