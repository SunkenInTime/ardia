#[cfg(unix)]
pub mod atomic;
#[cfg(unix)]
pub mod beneath;
#[cfg(windows)]
pub mod beneath_windows;
#[cfg(windows)]
pub use beneath_windows as beneath;
#[cfg(not(any(unix, windows)))]
#[path = "beneath_unsupported.rs"]
pub mod beneath;
pub mod durable;
pub mod file_coordination;
pub mod file_id;
pub mod fs_modes;
pub mod listing;
pub mod opened_file;
#[cfg_attr(target_os = "macos", path = "platform/macos.rs")]
mod platform;
#[cfg(unix)]
pub mod posix;
pub mod settled_times;
#[cfg(any(test, feature = "test-hooks"))]
pub mod sparse_files;
#[cfg(any(windows, test))]
mod swaps;
#[cfg(windows)]
pub use swaps::retry_windows_rename;
#[cfg(windows)]
pub mod windows_cloud;
#[cfg(windows)]
pub mod windows_identity;

#[cfg(windows)]
pub use windows_cloud::{hydrate_cloud_placeholder, is_cloud_placeholder};

#[cfg(windows)]
pub use platform::rename_with_retry;
#[cfg(not(windows))]
pub use std::fs::rename as rename_with_retry;

pub fn is_cloud_placeholder_attributes(attrs: u32) -> bool {
    const DIRECTORY: u32 = 0x10;
    const REPARSE_POINT: u32 = 0x400;
    const OFFLINE: u32 = 0x1000;
    const RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
    const RECALL_ON_OPEN: u32 = 0x0004_0000;
    attrs != u32::MAX
        && attrs & DIRECTORY == 0
        && attrs & REPARSE_POINT != 0
        && attrs & (OFFLINE | RECALL_ON_DATA_ACCESS | RECALL_ON_OPEN) != 0
}

#[cfg(test)]
mod tests {
    use super::is_cloud_placeholder_attributes;

    #[cfg(any(unix, windows))]
    #[test]
    fn read_bounded_accepts_exact_and_maximum_limits() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("data"), b"hello").unwrap();
        let folder = super::beneath::Folder::open(dir.path()).unwrap();
        for limit in [5, usize::MAX] {
            assert_eq!(
                folder.read_bounded("data", limit).unwrap().as_deref(),
                Some(b"hello".as_slice())
            );
        }
        let err = folder.read_bounded("data", 4).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::FileTooLarge);
        assert_eq!(folder.read_bounded("missing", 5).unwrap(), None);
    }

    #[test]
    fn only_offline_or_recalled_files_are_placeholders() {
        for flag in [0x1000, 0x0040_0000, 0x0004_0000] {
            assert!(is_cloud_placeholder_attributes(flag | 0x400));
            assert!(!is_cloud_placeholder_attributes(flag));
            assert!(!is_cloud_placeholder_attributes(flag | 0x400 | 0x10));
        }
        for attrs in [0, 0x80, 0x400, u32::MAX] {
            assert!(!is_cloud_placeholder_attributes(attrs));
        }
    }
}
