use std::fs::File;

pub fn grow(file: &File, len: u64) -> std::io::Result<()> {
    file.set_len(len)
}
