use std::path::Path;

use ardia_fs::fs_modes::UnixMode as _;

pub(super) fn private_dir(path: &Path) -> std::io::Result<()> {
    std::fs::DirBuilder::new().unix_mode(0o700).create(path)
}
