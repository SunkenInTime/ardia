use std::path::{Path, PathBuf};

pub(super) use super::paths::WatchMode;
use super::paths::{Root, paths_touch, stream_paths};

impl Root {
    pub(super) fn can_step_down(&self) -> bool {
        self.stream != self.real && self.again() != *self
    }

    pub(super) fn can_step_down_after(&self, changed: &Path) -> bool {
        paths_touch(changed, &self.real) && self.can_step_down()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct StreamWatch {
    pub(super) path: PathBuf,
    pub(super) mode: WatchMode,
    pub(super) is_root: bool,
}

pub(super) fn stream_mode(roots: &[Root], stream: &Path) -> WatchMode {
    let named = |path: &Path| {
        roots
            .iter()
            .any(|root| root.mode == WatchMode::Names && root.watched == path)
    };
    if roots.iter().any(|root| {
        root.mode == WatchMode::Recursive
            && root.real == root.stream
            && stream.starts_with(&root.real)
            && !(named(&root.watched) && root.real.is_dir())
    }) {
        WatchMode::Recursive
    } else if roots
        .iter()
        .any(|root| root.mode == WatchMode::Entries && root.real == stream && root.stream == stream)
    {
        WatchMode::Entries
    } else {
        WatchMode::Names
    }
}

fn ancestor_paths(streams: &[(PathBuf, WatchMode)]) -> std::collections::BTreeSet<PathBuf> {
    streams
        .iter()
        .flat_map(|(stream, _)| stream.ancestors().skip(1))
        .filter(|parent| {
            !parent.as_os_str().is_empty()
                && !streams.iter().any(|(stream, mode)| {
                    *parent == stream.as_path()
                        || (*mode == WatchMode::Recursive && parent.starts_with(stream))
                })
        })
        .map(Path::to_path_buf)
        .collect()
}

pub(super) fn watches(roots: &[Root]) -> Vec<StreamWatch> {
    let streams: Vec<_> = stream_paths(roots)
        .into_iter()
        .map(|stream| {
            let mode = stream_mode(roots, &stream);
            (stream, mode)
        })
        .collect();
    let ancestors = ancestor_paths(&streams)
        .into_iter()
        .map(|path| StreamWatch {
            path,
            mode: WatchMode::Names,
            is_root: false,
        });
    streams
        .into_iter()
        .map(|(path, mode)| StreamWatch {
            is_root: roots
                .iter()
                .any(|root| root.mode != WatchMode::Names && root.stream == path),
            path,
            mode,
        })
        .chain(ancestors)
        .collect()
}
