mod platform;

use std::path::{Path, PathBuf, is_separator};

pub type OnChange = Box<dyn Fn(Vec<String>) + Send + Sync>;

pub fn resolved(path: &str) -> String {
    std::fs::canonicalize(path)
        .ok()
        .and_then(|p| p.to_str().map(str::to_owned))
        .unwrap_or_else(|| trimmed(path).to_owned())
}

pub(super) fn trimmed(path: &str) -> &str {
    let trimmed = path.trim_end_matches(is_separator);
    if trimmed.len() < path.len() && platform::keeps_its_separator(Path::new(path)) {
        return &path[..trimmed.len() + 1];
    }
    trimmed
}

fn is_below(path: &str, ancestor: &str) -> bool {
    path.strip_prefix(ancestor).is_some_and(|rest| {
        !rest.is_empty() && (rest.starts_with(is_separator) || ancestor.ends_with(is_separator))
    })
}

pub fn touches(changed: &str, root: &str) -> bool {
    changed == root || is_below(changed, root) || is_below(root, changed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WatchMode {
    Recursive,
    Entries,
    Names,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Root {
    pub(super) watched: PathBuf,
    pub(super) real: PathBuf,
    pub(super) stream: PathBuf,
    pub(super) mode: WatchMode,
}

impl Root {
    pub(super) fn new(watched: impl Into<PathBuf>) -> Root {
        let watched = watched.into();
        let (stream, real) = existing_ancestor(&watched);
        Root {
            stream,
            real,
            watched,
            mode: WatchMode::Recursive,
        }
    }

    pub(super) fn entries(watched: impl Into<PathBuf>) -> Root {
        Root {
            mode: WatchMode::Entries,
            ..Root::new(watched)
        }
    }

    pub(super) fn name_only(watched: PathBuf) -> Root {
        let (Some(folder), Some(name)) = (watched.parent(), watched.file_name()) else {
            return Root::new(watched);
        };
        let (stream, folder) = existing_ancestor(folder);
        Root {
            stream,
            real: folder.join(name),
            watched,
            mode: WatchMode::Names,
        }
    }

    pub(super) fn again(&self) -> Root {
        match self.mode {
            WatchMode::Recursive => Root::new(self.watched.clone()),
            WatchMode::Entries => Root::entries(self.watched.clone()),
            WatchMode::Names => Root::name_only(self.watched.clone()),
        }
    }

    pub(super) fn list(paths: Vec<String>, names: Vec<PathBuf>) -> Vec<Root> {
        let names = names.into_iter().map(Root::name_only);
        paths.into_iter().map(Root::new).chain(names).collect()
    }
}

fn existing_ancestor(path: &Path) -> (PathBuf, PathBuf) {
    let mut at = path;
    while std::fs::symlink_metadata(at).is_err() {
        match at.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => at = parent,
            _ => break,
        }
    }
    let stream = std::fs::canonicalize(at)
        .ok()
        .filter(|path| platform::can_be_watched(path))
        .unwrap_or_else(|| at.to_path_buf());
    let rest = path.strip_prefix(at).unwrap_or(Path::new(""));
    let real = if rest.as_os_str().is_empty() {
        stream.clone()
    } else {
        stream.join(rest)
    };
    (stream, real)
}

pub(super) fn stream_paths(roots: &[Root]) -> Vec<PathBuf> {
    let mut paths: Vec<_> = roots.iter().map(|r| r.stream.clone()).collect();
    paths.sort();
    paths.dedup();
    paths
}

pub(super) fn path_is_below(path: &Path, ancestor: &Path) -> bool {
    path != ancestor && path.starts_with(ancestor)
}

pub(super) fn paths_touch(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

pub(super) fn reported_paths(paths: Vec<PathBuf>) -> Vec<String> {
    paths
        .into_iter()
        .map(|path| {
            path.into_os_string()
                .into_string()
                .unwrap_or_else(|path| path.to_string_lossy().into_owned())
        })
        .collect()
}

pub(super) const MUST_SCAN_SUB_DIRS: u32 = 0x0000_0001;
pub(super) const ROOT_CHANGED: u32 = 0x20;
const MOUNT: u32 = 0x40;
const UNMOUNT: u32 = 0x80;
pub(super) const REANCHOR_FLAGS: u32 = ROOT_CHANGED | MOUNT | UNMOUNT;
const PASS_THROUGH_FLAGS: u32 = MUST_SCAN_SUB_DIRS | REANCHOR_FLAGS;
pub(super) const ITEM_INODE_META_MOD: u32 = 0x0000_0400;
const ITEM_FINDER_INFO_MOD: u32 = 0x0000_2000;
const ITEM_CHANGE_OWNER: u32 = 0x0000_4000;
pub(super) const ITEM_XATTR_MOD: u32 = 0x0000_8000;
const METADATA_CHANGES: u32 =
    ITEM_INODE_META_MOD | ITEM_FINDER_INFO_MOD | ITEM_CHANGE_OWNER | ITEM_XATTR_MOD;
const ITEM_KINDS: u32 = 0x0001_0000 | 0x0002_0000 | 0x0004_0000 | 0x0010_0000 | 0x0020_0000;
const OWN_EVENT: u32 = 0x0008_0000;

pub(super) fn metadata_only(flags: u32) -> bool {
    flags & METADATA_CHANGES != 0 && flags & !(METADATA_CHANGES | ITEM_KINDS | OWN_EVENT) == 0
}

pub(super) fn root_matches(root: &Root, path: &Path, flags: u32) -> bool {
    if !paths_touch(path, &root.real) {
        return false;
    }
    if root.mode == WatchMode::Entries
        && root.stream == root.real
        && path_is_below(path, &root.real)
    {
        return path.parent() == Some(&root.real) || flags & PASS_THROUGH_FLAGS != 0;
    }
    if root.stream != root.real && path_is_below(&root.real, path) {
        return (flags & PASS_THROUGH_FLAGS) != 0 || std::fs::symlink_metadata(&root.real).is_ok();
    }
    true
}

pub(super) fn hits(roots: &[Root], changed: &[(PathBuf, u32)]) -> Vec<PathBuf> {
    roots
        .iter()
        .filter(|root| {
            changed
                .iter()
                .any(|(path, flags)| root_matches(root, path, *flags))
        })
        .map(|root| root.watched.clone())
        .collect()
}

pub(super) fn hit_paths(roots: &[Root], changed: &[(PathBuf, u32)]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for (path, flags) in changed {
        if !metadata_only(*flags)
            && roots.iter().any(|root| root_matches(root, path, *flags))
            && !out.contains(path)
        {
            out.push(path.clone());
        }
    }
    out
}
