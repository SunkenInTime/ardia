use std::path::{Path, PathBuf};

#[path = "search_path.rs"]
mod search_path;

pub const USES_BROWSER_LAUNCHER: bool = false;
pub const TELL_TERMINALS: Option<fn(&Path, bool)> = Some(search_path::tell_terminals);

pub fn program_dirs(data_dir: &Path, _: &Path) -> (PathBuf, PathBuf) {
    (data_dir.join("Programs"), data_dir.join("bin"))
}
