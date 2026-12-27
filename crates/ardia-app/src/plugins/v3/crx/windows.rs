use std::path::Path;

pub fn install_path_bytes(path: &Path) -> Result<Vec<u8>, String> {
    use std::os::windows::ffi::OsStrExt as _;
    let absolute = std::path::absolute(path).map_err(|error| error.to_string())?;
    let mut wide: Vec<u16> = absolute.as_os_str().encode_wide().collect();
    if wide.get(1) == Some(&u16::from(b':'))
        && let Some(drive) = wide.first_mut()
        && (u16::from(b'a')..=u16::from(b'z')).contains(drive)
    {
        *drive -= u16::from(b'a' - b'A');
    }
    Ok(wide.iter().flat_map(|unit| unit.to_le_bytes()).collect())
}
