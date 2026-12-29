use std::fs::{DirBuilder, File, Metadata, OpenOptions};
use std::path::Path;

use super::{OpenFlags, UnixMode};

pub const KEEPS_EXECUTE_BITS: bool = true;
pub const NO_FOLLOW: i32 = libc::O_NOFOLLOW;
pub const NO_WAIT: i32 = libc::O_NONBLOCK;

impl UnixMode for OpenOptions {
    fn unix_mode(&mut self, mode: u32) -> &mut Self {
        use std::os::unix::fs::OpenOptionsExt;
        self.mode(mode)
    }
}

impl UnixMode for DirBuilder {
    fn unix_mode(&mut self, mode: u32) -> &mut Self {
        use std::os::unix::fs::DirBuilderExt;
        self.mode(mode)
    }
}

impl OpenFlags for OpenOptions {
    fn open_flags(&mut self, flags: i32) -> &mut Self {
        use std::os::unix::fs::OpenOptionsExt;
        self.custom_flags(flags)
    }
}

pub fn mode_of(meta: &Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode()
}

pub fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

pub fn set_file_mode(file: &File, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    file.set_permissions(std::fs::Permissions::from_mode(mode))
}

pub fn is_runnable_file(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    std::fs::metadata(path).is_ok_and(|meta| meta.is_file())
        && std::ffi::CString::new(path.as_os_str().as_bytes()).is_ok_and(|file| unsafe {
            libc::faccessat(libc::AT_FDCWD, file.as_ptr(), libc::X_OK, libc::AT_EACCESS) == 0
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_runnable_exactly_when_this_user_can_start_it() {
        let dir = tempfile::tempdir().unwrap();
        for mode in [0o755, 0o700, 0o500, 0o641, 0o614, 0o644, 0o611, 0o000] {
            let program = dir.path().join(format!("{mode:o}"));
            std::fs::write(&program, "#!/bin/sh\nexit 0\n").unwrap();
            set_mode(&program, mode).unwrap();
            let link = dir.path().join(format!("link to {mode:o}"));
            std::os::unix::fs::symlink(&program, &link).unwrap();
            let starts = std::process::Command::new(&program)
                .status()
                .map_err(|error| error.kind())
                != Err(std::io::ErrorKind::PermissionDenied);
            for path in [&program, &link] {
                assert_eq!(is_runnable_file(path), starts, "{mode:o}: {path:?}");
            }
        }
        std::fs::create_dir(dir.path().join("folder")).unwrap();
        for path in ["folder", "missing", "with\0nul"] {
            assert!(!is_runnable_file(&dir.path().join(path)), "{path:?}");
        }
    }
}
