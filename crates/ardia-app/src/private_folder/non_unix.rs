use std::io;
use std::path::Path;

pub fn ensure(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)
}
