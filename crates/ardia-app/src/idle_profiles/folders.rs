use std::path::{Path, PathBuf};

use ardia_engine::{BrowserEngine, EngineBackend};
use ardia_state::{BrowserState, ProfileId};
use sha2::{Digest as _, Sha256};

fn single_folder_component(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', '\0'])
}

pub(super) fn dir_identity_match(a: &Path, b: &Path) -> Option<bool> {
    ardia_fs::file_id::same_target(a, b)
}

pub(super) fn is_linked_folder(data: Option<&DataFolder>, folder: &str) -> bool {
    data.is_some_and(|data| data.profile(folder).is_symlink())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ContainerWork {
    Clear,
    Delete,
}

#[derive(Clone, Debug)]
pub(super) struct DataFolder {
    path: PathBuf,
    backend: EngineBackend,
}

impl DataFolder {
    pub(super) fn of(engine: &dyn BrowserEngine) -> Option<Self> {
        let info = engine.profile_info(engine.default_profile().ok()?).ok()?;
        let path = Path::new(&info.path).parent()?;
        path.is_absolute().then(|| Self {
            path: path.to_path_buf(),
            backend: engine.backend(),
        })
    }

    pub(super) fn profile(&self, folder: &str) -> PathBuf {
        self.path.join(name_on_disk(folder, self.backend))
    }
}

fn name_on_disk(folder: &str, backend: EngineBackend) -> String {
    ardia_engine::desktop::profile_folder_on_disk(folder, backend == EngineBackend::Windows)
}

pub(crate) fn profile_dir_on_disk(engine: &dyn BrowserEngine, profile_dir: &str) -> PathBuf {
    let dir = Path::new(profile_dir);
    match dir.file_name().and_then(|name| name.to_str()) {
        Some(name) if name.starts_with("Profile ") => {
            dir.with_file_name(name_on_disk(name, engine.backend()))
        }
        _ => dir.to_path_buf(),
    }
}

pub(crate) fn folder_known_missing(engine: &dyn BrowserEngine, folder: &str) -> bool {
    DataFolder::of(engine)
        .is_some_and(|data| matches!(data.profile(folder).try_exists(), Ok(false)))
}

pub(super) fn container_folder(container: &str) -> PathBuf {
    let hash: String = Sha256::digest(container.as_bytes())
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02X}"))
        .collect();
    Path::new("Storage")
        .join("ext")
        .join(format!("ardia-container-{hash}"))
}

pub(super) fn same_folder_in(data: Option<&DataFolder>, a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    if single_folder_component(a)
        && single_folder_component(b)
        && let Some(data) = data
        && let Some(same) = dir_identity_match(&data.profile(a), &data.profile(b))
    {
        return same;
    }
    a.eq_ignore_ascii_case(b)
}

pub(crate) fn same_folder(a: &str, b: &str, engine: Option<&dyn BrowserEngine>) -> bool {
    a == b || same_folder_in(engine.and_then(DataFolder::of).as_ref(), a, b)
}

pub(crate) fn same_profile_folder(
    state: &BrowserState,
    other: &ProfileId,
    folder: &str,
    engine: Option<&dyn BrowserEngine>,
) -> bool {
    let other_folder = crate::reconcile::canonical_profile_folder(state, other);
    same_folder(&other_folder, folder, engine)
}

#[cfg(test)]
mod tests;
