use std::io;
use std::path::{Path, PathBuf};

use super::super::durable::{Durable, write_atomic};
use super::super::model::{CommitError, Effect, HeadId, Txn};
use super::super::writer::{SyncStore, store_root};
use super::{KEYS_HELD, is_legacy_copy, sealed_legacy_left};

pub fn read_held_keys(fs: &dyn Durable, data_dir: &Path) -> io::Result<Vec<String>> {
    fs.read(&store_root(data_dir).join(KEYS_HELD))?
        .map(|bytes| serde_json::from_slice(&bytes).map_err(io::Error::other))
        .transpose()
        .map(Option::unwrap_or_default)
}

pub fn held_keys(fs: &dyn Durable, data_dir: &Path) -> Vec<String> {
    read_held_keys(fs, data_dir).unwrap_or_default()
}

pub fn hold_key(fs: &dyn Durable, data_dir: &Path, device: &str) -> io::Result<()> {
    let mut held = read_held_keys(fs, data_dir)?;
    if held.iter().any(|known| known == device) {
        return Ok(());
    }
    held.push(device.to_owned());
    let bytes = serde_json::to_vec(&held).map_err(io::Error::other)?;
    write_atomic(fs, &store_root(data_dir), KEYS_HELD, &bytes)
}

pub fn keys_wait(fs: &dyn Durable, data_dir: &Path) -> io::Result<bool> {
    Ok(sealed_legacy_left(fs, data_dir) || !read_held_keys(fs, data_dir)?.is_empty())
}

fn flush_removed_legacy(fs: &dyn Durable, data_dir: &Path) -> io::Result<()> {
    let root = store_root(data_dir);
    let mut folders: Vec<PathBuf> = fs
        .list(&root)?
        .iter()
        .filter(|name| is_legacy_copy(name))
        .map(|name| root.join(name))
        .collect();
    folders.extend([root, data_dir.to_path_buf()]);
    for folder in &folders {
        match fs.fsync_dir(folder) {
            Err(problem) if problem.kind() == io::ErrorKind::NotFound => {}
            flushed => flushed?,
        }
    }
    Ok(())
}

pub(super) fn release_held_keys(
    store: &mut SyncStore,
    fs: &dyn Durable,
    data_dir: &Path,
) -> Result<Option<HeadId>, CommitError> {
    let held =
        read_held_keys(fs, data_dir).map_err(|problem| CommitError::Io(problem.to_string()))?;
    if held.is_empty() || !store.initialized() || sealed_legacy_left(fs, data_dir) {
        return Ok(None);
    }
    flush_removed_legacy(fs, data_dir).map_err(|problem| CommitError::Io(problem.to_string()))?;
    let head = store.head();
    let effects: Vec<Effect> = held
        .into_iter()
        .filter(|device| head.device.as_deref() != Some(device.as_str()))
        .map(|device| Effect::ForgetKey { device })
        .collect();
    let released = if effects.is_empty() {
        None
    } else {
        let base = head.id;
        let setup = head.setup.clone();
        Some(store.commit(
            base,
            Txn {
                setup,
                effects,
                ..Txn::default()
            },
        )?)
    };
    let root = store_root(data_dir);
    fs.remove(&root.join(KEYS_HELD))
        .and_then(|()| fs.fsync_dir(&root))
        .map_err(|problem| CommitError::Io(problem.to_string()))?;
    Ok(released)
}

pub(super) fn release_or_log(store: &mut SyncStore, fs: &dyn Durable, data_dir: &Path) {
    if let Err(problem) = release_held_keys(store, fs, data_dir) {
        log::warn!(
            "[sync] the old sync files are gone, but their key wasn't let go yet: {problem}"
        );
    }
}
