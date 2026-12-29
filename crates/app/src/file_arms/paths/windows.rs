use super::Placed;

const REASON: &str = "unsupported";

pub fn resolved(path: &str) -> Option<String> {
    let _ = path;
    None
}

pub fn chosen_path(value: &str) -> Result<String, &'static str> {
    let _ = value;
    Err(REASON)
}

pub fn download_target(value: &str) -> Result<(String, bool), &'static str> {
    let _ = value;
    Err(REASON)
}

pub fn free_path_in(folder: &str, name: &str) -> Result<String, &'static str> {
    let _ = (folder, name);
    Err(REASON)
}

pub fn make_dir(path: &str, mode: u32) -> Result<(), i32> {
    let _ = (path, mode);
    Err(libc::ENOSYS)
}

pub fn remove_empty_dir(path: &str) {
    let _ = std::fs::remove_dir(path);
}

pub fn private_folder(folder: &str) -> bool {
    let _ = folder;
    false
}

pub fn stage_upload(canonical: &str, dir: &str) -> Result<String, &'static str> {
    let _ = (canonical, dir);
    Err(REASON)
}

pub fn plan_staging(
    folder: &str,
    tag: &str,
    name: &str,
    fallback_root: Option<&str>,
) -> Result<(String, String), &'static str> {
    let _ = (folder, tag, name, fallback_root);
    Err(REASON)
}

pub fn place_file(source: &str, target: &str) -> Placed {
    let _ = (source, target);
    Placed::failure(REASON)
}
