use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ardia_fs::settled_times::AskedAt;

use super::platform::{self, TreeEntryKind, file_stamp_kind, remove_sealed_file};
use super::{
    Limits, Pinned, PinnedFile, digest_lines, is_real_folder, is_reparse, random_suffix,
    sha256_file,
};
use crate::fs_modes::{KEEPS_EXECUTE_BITS, mode_of, pinned_executable, set_mode};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeStamp {
    entries: Vec<TreeEntryStamp>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TreeEntryStamp {
    name: String,
    kind: TreeEntryKind,
}

pub fn tree_stamp(root: &Path) -> Option<TreeStamp> {
    stamp_and_see(root, |_| {})
}

pub fn settled_tree_stamp(root: &Path) -> Option<(TreeStamp, bool)> {
    let asked_at = AskedAt::now();
    let mut settled = true;
    let stamp = stamp_and_see(root, |file| {
        settled &= asked_at.sees_every_later_change_to(file);
    })?;
    Some((stamp, settled))
}

fn stamp_and_see(root: &Path, mut see: impl FnMut(&std::fs::Metadata)) -> Option<TreeStamp> {
    let root_meta = std::fs::symlink_metadata(root).ok()?;
    if !root_meta.is_dir() || is_reparse(&root_meta) {
        return None;
    }
    let mut entries = Vec::new();
    let mut pending = vec![String::new()];
    while let Some(relative) = pending.pop() {
        for entry in std::fs::read_dir(root.join(&relative)).ok()? {
            let entry = entry.ok()?;
            let file_name = entry.file_name();
            let leaf = file_name.to_str()?;
            let name = if relative.is_empty() {
                leaf.to_owned()
            } else {
                format!("{relative}/{leaf}")
            };
            let path = root.join(&name);
            let (meta, id) = ardia_fs::file_id::entry(&path).ok()?;
            if meta.is_dir() && !is_reparse(&meta) {
                entries.push(TreeEntryStamp {
                    name: name.clone(),
                    kind: TreeEntryKind::Dir,
                });
                pending.push(name);
            } else if meta.is_file() && !is_reparse(&meta) {
                see(&meta);
                let executable = pinned_executable(u64::from(mode_of(&meta)), KEEPS_EXECUTE_BITS);
                entries.push(TreeEntryStamp {
                    name,
                    kind: file_stamp_kind(&meta, id, executable),
                });
            } else {
                return None;
            }
        }
    }
    entries.sort_by(|left, right| left.name.cmp(&right.name));
    Some(TreeStamp { entries })
}

#[cfg(test)]
static TREE_HASHES: std::sync::Mutex<Vec<(std::path::PathBuf, std::thread::ThreadId)>> =
    std::sync::Mutex::new(Vec::new());

#[cfg(test)]
pub fn tree_hashes_so_far() -> usize {
    TREE_HASHES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .len()
}

#[cfg(test)]
pub fn threads_that_hashed(root: &Path, since: usize) -> Vec<std::thread::ThreadId> {
    TREE_HASHES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .skip(since)
        .filter(|(hashed, _)| hashed.starts_with(root))
        .map(|(_, thread)| *thread)
        .collect()
}

pub fn tree_pinned(root: &Path) -> Option<Pinned> {
    #[cfg(test)]
    TREE_HASHES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push((root.to_path_buf(), std::thread::current().id()));
    tree_pinned_as(root, KEEPS_EXECUTE_BITS)
}

pub(super) fn tree_pinned_as(root: &Path, keeps_execute_bits: bool) -> Option<Pinned> {
    if !is_real_folder(root) {
        return None;
    }
    let limits = Limits::default();
    let mut remaining = limits.expanded;
    let mut lines = Vec::new();
    let mut files = BTreeMap::new();
    let mut pending = vec![String::new()];
    while let Some(relative) = pending.pop() {
        for entry in std::fs::read_dir(root.join(&relative)).ok()? {
            let entry = entry.ok()?;
            let file_name = entry.file_name();
            let leaf = file_name.to_str()?;
            let name = if relative.is_empty() {
                leaf.to_owned()
            } else {
                format!("{relative}/{leaf}")
            };
            let path = root.join(&name);
            let meta = std::fs::symlink_metadata(&path).ok()?;
            if is_reparse(&meta)
                || lines.len() >= limits.entries
                || !super::archive::portable_piece(leaf)
            {
                return None;
            }
            if meta.is_dir() {
                lines.push((name.clone(), format!("d {name}\n")));
                pending.push(name);
            } else if meta.is_file() {
                remaining = remaining.checked_sub(meta.len())?;
                let digest = sha256_file(&path)?;
                let executable = pinned_executable(u64::from(mode_of(&meta)), keeps_execute_bits);
                let mode = if executable { "755" } else { "644" };
                lines.push((name.clone(), format!("f {mode} {digest} {name}\n")));
                files.insert(name, PinnedFile { digest, executable });
            } else {
                return None;
            }
        }
    }
    Some(Pinned {
        payload: digest_lines(lines),
        files,
    })
}

impl Pinned {
    pub fn changed_in(&self, relative: &str, folder: &Path) -> Option<Vec<String>> {
        let found = tree_pinned(folder)?;
        let then = self.contents_beneath(relative);
        let now = found.contents_beneath("");
        let names: BTreeSet<&str> = then.keys().chain(now.keys()).copied().collect();
        let changed = names
            .into_iter()
            .filter(|name| then.get(name) != now.get(name));
        Some(changed.map(str::to_owned).collect())
    }

    pub fn is_what_was_copied(&self, relative: &str, copy: &Path) -> bool {
        let never_copied = |name: &String| name.split('/').any(|part| part.starts_with('.'));
        match self.file(relative) {
            Some(file) => sha256_file(copy).is_some_and(|digest| digest == file.digest),
            None => self
                .changed_in(relative, copy)
                .is_some_and(|changed| changed.iter().all(never_copied)),
        }
    }

    fn contents_beneath(&self, relative: &str) -> BTreeMap<&str, &str> {
        let inside = |name| match relative {
            "" => Some(name),
            relative => str::strip_prefix(name, relative)?.strip_prefix('/'),
        };
        self.files
            .iter()
            .filter_map(|(name, file)| Some((inside(name.as_str())?, file.digest.as_str())))
            .collect()
    }
}

fn walk_tree(root: &Path, visit: &mut dyn FnMut(&Path, &std::fs::Metadata) -> bool) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(root) else {
        return false;
    };
    if meta.is_dir() && !is_reparse(&meta) {
        let Ok(entries) = std::fs::read_dir(root) else {
            return false;
        };
        for entry in entries {
            let Ok(entry) = entry else {
                return false;
            };
            if !walk_tree(&entry.path(), visit) {
                return false;
            }
        }
    }
    visit(root, &meta)
}

pub fn seal(root: &Path) -> bool {
    walk_tree(root, &mut |path, meta| {
        if is_reparse(meta) {
            return false;
        }
        let mode = mode_of(meta) & 0o777;
        let sealed = if meta.is_dir() || mode & 0o111 != 0 {
            0o555
        } else {
            0o444
        };
        set_mode(path, sealed).is_ok()
    })
}

pub fn is_sealed(root: &Path) -> bool {
    walk_tree(root, &mut |_, meta| {
        !is_reparse(meta) && mode_of(meta) & 0o222 == 0
    })
}

fn unseal(root: &Path) {
    let Ok(meta) = std::fs::symlink_metadata(root) else {
        return;
    };
    if is_reparse(&meta) {
        return;
    }
    if meta.is_dir() {
        let _ = set_mode(root, 0o700);
        if let Ok(entries) = std::fs::read_dir(root) {
            for entry in entries.flatten() {
                unseal(&entry.path());
            }
        }
    } else if meta.is_file() {
        platform::unseal_file(root);
    }
}

pub fn discard(path: &Path) {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return;
    };
    if !meta.is_dir() {
        let _ = remove_sealed_file(path);
        return;
    }
    unseal(path);
    let trash = path.with_file_name(format!(".trash-{}", random_suffix()));
    let doomed = if std::fs::rename(path, &trash).is_ok() {
        trash
    } else {
        path.to_path_buf()
    };
    let _ = std::fs::remove_dir_all(doomed);
}

#[cfg(test)]
mod copied_tests {
    use super::*;

    #[test]
    fn a_copy_counts_only_while_every_file_is_the_one_that_was_checked() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("kit");
        std::fs::create_dir_all(root.join("ext/inner")).unwrap();
        std::fs::create_dir_all(root.join("ext-other")).unwrap();
        for file in ["ext/a.js", "ext/inner/b.js", "ext/.notes", "ext-other/c.js"] {
            std::fs::write(root.join(file), file).unwrap();
        }
        std::fs::write(root.join("packed.crx"), "packed").unwrap();
        let pinned = tree_pinned(&root).unwrap();
        let copied = |relative: &str| pinned.is_what_was_copied(relative, &root.join(relative));
        assert!(copied("ext") && copied("ext/inner") && copied("packed.crx"));
        std::fs::remove_file(root.join("ext/.notes")).unwrap();
        assert!(copied("ext"), "hidden files are never copied");
        assert!(!pinned.is_what_was_copied("ext", &root.join("ext-other")));
        assert!(!pinned.is_what_was_copied("ext", &root.join("gone")));
        assert!(!pinned.is_what_was_copied("gone", &root.join("ext")));

        std::fs::write(root.join("ext/new.js"), "new").unwrap();
        assert!(!copied("ext") && copied("ext/inner"), "a file was added");
        std::fs::remove_file(root.join("ext/new.js")).unwrap();
        std::fs::write(root.join("ext/inner/b.js"), "other").unwrap();
        std::fs::write(root.join("packed.crx"), "other!").unwrap();
        assert!(!copied("ext") && !copied("packed.crx"), "a file was edited");
        assert_eq!(
            pinned.changed_in("", &root).unwrap(),
            vec!["ext/.notes", "ext/inner/b.js", "packed.crx"]
        );
        std::fs::remove_file(root.join("ext/inner/b.js")).unwrap();
        assert!(!copied("ext"), "a file is missing");
    }
}

#[cfg(test)]
mod replaced_tests {
    use super::*;

    #[test]
    fn a_replaced_file_of_the_same_length_and_times_changes_the_tree() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("kit");
        std::fs::create_dir(&root).unwrap();
        let [file, other] = [root.join("main.js"), scratch.path().join("other")];
        std::fs::write(&file, "three").unwrap();
        std::fs::write(&other, "seven").unwrap();
        ardia_fs::file_id::give_the_same_times([&file, &other]);
        let before = tree_stamp(&root).unwrap();
        assert_eq!(tree_stamp(&root).unwrap(), before);
        std::fs::rename(&other, &file).unwrap();
        assert_ne!(tree_stamp(&root).unwrap(), before);
    }
}
