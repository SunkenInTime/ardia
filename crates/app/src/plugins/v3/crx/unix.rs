use std::path::Path;

fn resolved(path: &Path) -> Result<std::path::PathBuf, String> {
    if let Ok(real) = std::fs::canonicalize(path) {
        return Ok(real);
    }
    let name = path.file_name().ok_or("the extension folder has no name")?;
    let parent = path
        .parent()
        .ok_or("the extension folder has no parent folder")?;
    std::fs::canonicalize(parent)
        .map(|parent| parent.join(name))
        .map_err(|error| error.to_string())
}

pub fn install_path_bytes(path: &Path) -> Result<Vec<u8>, String> {
    use std::os::unix::ffi::OsStrExt as _;
    Ok(resolved(path)?.as_os_str().as_bytes().to_vec())
}
