use std::os::unix::ffi::OsStrExt;
use std::path::Path;

pub fn writable(folder: &Path) -> bool {
    let Ok(path) = std::ffi::CString::new(folder.as_os_str().as_bytes()) else {
        return false;
    };
    unsafe { libc::access(path.as_ptr(), libc::W_OK) == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_owned_folder_is_writable_and_a_missing_or_unnameable_one_is_not() {
        let dir = crate::test_folders::tempdir().unwrap();
        assert!(writable(dir.path()));
        assert!(!writable(&dir.path().join("missing")));
        assert!(!writable(Path::new("nul\0inside")));
    }
}
