use std::io;

use state::sync_engine::scope::TransportError;

use crate::vault::access::Left;

#[derive(Debug, thiserror::Error)]
pub(crate) enum Problem {
    #[error("Google Drive is unavailable. Check your connection and try again.")]
    Unavailable,
    #[error("The Google Drive sync marker isn’t visible yet.")]
    MarkerNotVisible,
    #[error("Reconnect Google Drive to keep syncing.")]
    Access,
    #[error("Google Drive is limiting sync requests.")]
    Limited,
    #[error("Google Drive’s storage or daily quota was reached.")]
    Quota,
    #[error("Google Drive returned an incomplete sync response.")]
    Invalid,
    #[error("This sync file is too large for Google Drive sync.")]
    TooLarge,
    #[error("This Google Drive sync was deleted. Set up a new sync instead.")]
    Deleted,
    #[error("Sync was cancelled")]
    Cancelled,
}

impl From<Left> for Problem {
    fn from(_: Left) -> Self {
        Self::Cancelled
    }
}

impl From<Problem> for io::Error {
    fn from(value: Problem) -> Self {
        Self::other(value)
    }
}

impl From<Problem> for TransportError {
    fn from(value: Problem) -> Self {
        Self::Unreadable(value.to_string())
    }
}
