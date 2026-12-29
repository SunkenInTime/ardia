use std::path::{Path, PathBuf};

pub const USES_BROWSER_LAUNCHER: bool = true;
pub const TELL_TERMINALS: Option<fn(&Path, bool)> = None;

pub fn program_dirs(data_dir: &Path, home: &Path) -> (PathBuf, PathBuf) {
    (data_dir.join("Programs"), home.join(".local/bin"))
}
