#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub use unix::{StagedCrx, reclaim_dropped_crx_staging, stage_dropped_crx};
#[cfg(windows)]
pub use windows::{StagedCrx, reclaim_dropped_crx_staging, stage_dropped_crx};

pub const MAX_DROPPED_CRX: u64 = 1 << 30;
pub const DROPPED_CRX_FOLDER: &str = "DroppedExtensions";
const STAGED_CRX_NAME: &str = "extension.crx";
const STAGING_PREFIX: &str = "ardia-crx-";
const STAGING_MARKER: &str = ".ardia-staged-crx";

static STAGED_THIS_RUN: parking_lot::Mutex<std::collections::BTreeSet<String>> =
    parking_lot::Mutex::new(std::collections::BTreeSet::new());

fn refused(why: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, why.to_owned())
}

fn is_staging_name(name: &[u8]) -> bool {
    name.strip_prefix(STAGING_PREFIX.as_bytes())
        .is_some_and(|id| id.len() == 32 && id.iter().all(u8::is_ascii_hexdigit))
}
