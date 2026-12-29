use std::path::Path;

pub(super) const START_FLAGS: [u32; 2] = [0, 0];

pub fn session_ending() -> bool {
    false
}

pub(super) fn start(_path: &Path, _args: &[&str], _flags: u32) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "the Windows installer runs only on Windows",
    ))
}
