use std::path::{Path, PathBuf};

use ardia_platform::OsKind;
use ardia_telemetry::native_crash::dump_folder;

pub(super) const SYSTEM_WRITES_REPORTS: bool = OsKind::current().is_mac();
pub(super) const DUMPS_NEED_A_TRUSTED_START: bool = OsKind::current().is_windows();

pub(super) fn current_database(profile: &Path, dump_location: Option<&Path>) -> Option<PathBuf> {
    crash_database(OsKind::current(), profile, dump_location)
}

pub fn crash_database(os: OsKind, profile: &Path, dump_location: Option<&Path>) -> Option<PathBuf> {
    match os {
        OsKind::Mac => None,
        OsKind::Linux => {
            dump_folder::linux_database(profile, dump_location, crate::cli::same_folder)
        }
        OsKind::Windows => dump_folder::windows_database(profile, dump_location),
    }
}
