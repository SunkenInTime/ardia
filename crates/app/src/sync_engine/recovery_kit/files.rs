use std::path::{Path, PathBuf};

use crate::fs_modes::UnixMode as _;

#[cfg_attr(unix, path = "files/unix.rs")]
#[cfg_attr(windows, path = "files/windows.rs")]
mod platform;

pub(super) use platform::still_running;

pub struct TempKit(Option<PathBuf>);

impl TempKit {
    pub fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }

    pub fn path(&self) -> Option<&Path> {
        self.0.as_deref()
    }

    pub fn keep(&mut self) {
        self.0 = None;
    }
}

impl Drop for TempKit {
    fn drop(&mut self) {
        if let Some(path) = self.path() {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub(super) fn write_private_atomic(
    dir: &Path,
    target: &Path,
    suffix: &str,
    bytes: &[u8],
) -> std::io::Result<()> {
    use std::io::Write;

    let staging = dir.join(format!(".{}{suffix}", uuid::Uuid::new_v4()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .unix_mode(0o600)
        .open(&staging)?;
    let mut guard = TempKit::new(staging.clone());
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&staging, target)?;
    guard.keep();
    Ok(())
}
