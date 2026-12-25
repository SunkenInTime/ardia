use ardia_state::{BrowserState, ProfileId};
use sha2::{Digest as _, Sha256};

pub(crate) fn on_disk(profile_dir: &str) -> std::path::PathBuf {
    on_disk_for(profile_dir, ardia_platform::OsKind::current().is_windows())
}

fn on_disk_for(profile_dir: &str, windows: bool) -> std::path::PathBuf {
    let path = std::path::Path::new(profile_dir);
    match path.file_name().and_then(std::ffi::OsStr::to_str) {
        Some(folder) if folder.starts_with("Profile ") => path.with_file_name(
            ardia_engine::desktop::profile_folder_on_disk(folder, windows),
        ),
        _ => path.to_path_buf(),
    }
}

fn single_folder_component(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', '\0'])
}

#[cfg(unix)]
pub(super) fn dir_identity_match(a: &std::path::Path, b: &std::path::Path) -> Option<bool> {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(meta_a), Ok(meta_b)) => {
            Some(meta_a.dev() == meta_b.dev() && meta_a.ino() == meta_b.ino())
        }
        (Ok(_), Err(err)) | (Err(err), Ok(_)) if err.kind() == std::io::ErrorKind::NotFound => {
            Some(false)
        }
        _ => None,
    }
}

#[cfg(not(unix))]
pub(super) fn dir_identity_match(a: &std::path::Path, b: &std::path::Path) -> Option<bool> {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => Some(ca == cb),
        (Ok(_), Err(err)) | (Err(err), Ok(_)) if err.kind() == std::io::ErrorKind::NotFound => {
            Some(false)
        }
        _ => None,
    }
}

pub(super) fn is_linked_folder(data: Option<&std::path::Path>, folder: &str) -> bool {
    data.is_some_and(|data| data.join(on_disk(folder)).is_symlink())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ContainerWork {
    Clear,
    Delete,
}

pub(crate) fn folder_known_missing(engine: &dyn ardia_engine::BrowserEngine, folder: &str) -> bool {
    engine
        .default_profile()
        .ok()
        .and_then(|id| engine.profile_info(id).ok())
        .and_then(|info| {
            std::path::Path::new(&info.path)
                .parent()
                .filter(|dir| dir.is_absolute())
                .map(|dir| dir.join(on_disk(folder)))
        })
        .is_some_and(|path| matches!(path.try_exists(), Ok(false)))
}

pub(crate) fn data_folder(engine: &dyn ardia_engine::BrowserEngine) -> Option<std::path::PathBuf> {
    let info = engine.profile_info(engine.default_profile().ok()?).ok()?;
    std::path::Path::new(&info.path)
        .parent()
        .filter(|dir| dir.is_absolute())
        .map(std::path::Path::to_path_buf)
}

pub(super) fn container_folder(container: &str) -> std::path::PathBuf {
    let hash: String = Sha256::digest(container.as_bytes())
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02X}"))
        .collect();
    std::path::Path::new("Storage")
        .join("ext")
        .join(format!("ardia-container-{hash}"))
}

pub(crate) fn same_folder_in(data: Option<&std::path::Path>, a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    if single_folder_component(a)
        && single_folder_component(b)
        && let Some(data) = data
        && let Some(same) = dir_identity_match(&data.join(on_disk(a)), &data.join(on_disk(b)))
    {
        return same;
    }
    a.eq_ignore_ascii_case(b)
}

pub(crate) fn same_folder(
    a: &str,
    b: &str,
    engine: Option<&dyn ardia_engine::BrowserEngine>,
) -> bool {
    a == b || same_folder_in(engine.and_then(data_folder).as_deref(), a, b)
}

pub(crate) fn same_profile_folder(
    state: &BrowserState,
    other: &ProfileId,
    folder: &str,
    engine: Option<&dyn ardia_engine::BrowserEngine>,
) -> bool {
    let other_folder = crate::reconcile::canonical_profile_folder(state, other);
    same_folder(&other_folder, folder, engine)
}

#[cfg(test)]
mod tests {
    use super::on_disk_for;
    use std::path::Path;

    #[test]
    fn a_profile_is_read_from_the_folder_its_engine_keeps_it_in() {
        let data = Path::new("data").join("Chromium");
        for (named, windows, elsewhere) in [
            ("Default", "Default", "Default"),
            ("Profile p-1", "Ardia p-1", "Profile p-1"),
            ("Profile Work", "Ardia _57ork", "Profile Work"),
            ("Ardia p-1", "Ardia p-1", "Ardia p-1"),
        ] {
            let dir = data.join(named);
            let dir = dir.to_str().unwrap();
            assert_eq!(on_disk_for(dir, true), data.join(windows));
            assert_eq!(on_disk_for(dir, false), data.join(elsewhere));
            assert_eq!(on_disk_for(named, true), Path::new(windows));
        }
        assert_eq!(on_disk_for("", true), Path::new(""));
    }
}
