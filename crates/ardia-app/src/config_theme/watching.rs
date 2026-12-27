use std::ffi::OsString;
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use ardia_state::automation_rules::HOOKS_FILE;

use super::{CONFIG_FILE, ConfigTheme, ThemeName};
use crate::folder_watch::FolderWatcher;
use crate::quit_stops::Stops;

#[derive(Default)]
pub(super) enum Watch {
    #[default]
    Idle,
    Live(Arc<FolderWatcher>),
    Stopped,
}

pub(super) type UsedWatcher = Option<Arc<FolderWatcher>>;

#[cfg(test)]
pub(super) type Meanwhile = Box<dyn FnOnce(&Arc<FolderWatcher>) + Send>;

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Watched {
    paths: Vec<String>,
    names: Vec<PathBuf>,
}

const MAX_LINKS: usize = 40;

fn links_and_end(path: &Path) -> Vec<PathBuf> {
    let parts = |path: &Path| -> Vec<OsString> {
        let parts = path.components().rev();
        parts.map(|part| part.as_os_str().to_owned()).collect()
    };
    let mut found = Vec::new();
    let mut at = PathBuf::new();
    let mut left = parts(path);
    while let Some(part) = left.pop() {
        if part == ".." {
            at.pop();
            continue;
        }
        let next = at.join(part);
        let Ok(target) = std::fs::read_link(&next) else {
            at = next;
            continue;
        };
        if found.len() == MAX_LINKS {
            return found;
        }
        found.push(next);
        left.extend(parts(&target));
    }
    found.push(at);
    found
}

fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

fn is_open_file(path: &Path) -> bool {
    use crate::fs_modes::OpenFlags;
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
        && std::fs::OpenOptions::new()
            .read(true)
            .open_flags(crate::fs_modes::NO_WAIT)
            .open(path)
            .is_ok()
}

impl ConfigTheme {
    fn own_links(&self, name: &ThemeName) -> Vec<PathBuf> {
        let mut linked = vec![CONFIG_FILE.to_owned(), "themes".to_owned()];
        if let ThemeName::File(theme) = name {
            linked.push(format!("themes/{theme}.json"));
        }
        let mut found = Vec::new();
        for dir in std::iter::once(&self.config_dir).chain(&self.cli_dir) {
            let dir = real(dir);
            for file in &linked {
                let mut links = links_and_end(&dir.join(file));
                links.pop();
                found.extend(links);
            }
            found.extend(links_and_end(&dir.join(HOOKS_FILE)));
        }
        found
    }

    pub(super) fn to_watch(&self, name: &ThemeName) -> Watched {
        let mut paths = self.watch_paths(name);
        let covered: Vec<PathBuf> = paths
            .iter()
            .flat_map(|path| [PathBuf::from(path), real(Path::new(path))])
            .collect();
        let outside = |name: &PathBuf| {
            name.parent().is_some() && !covered.iter().any(|path| name.starts_with(path))
        };
        let mut own = self.own_links(name);
        own.retain(outside);
        let mut names: Vec<PathBuf> = self
            .hooks_dirs
            .iter()
            .filter(|dir| **dir != self.config_dir && Some(*dir) != self.cli_dir.as_ref())
            .flat_map(|dir| links_and_end(&dir.join(HOOKS_FILE)))
            .filter(outside)
            .collect();
        let mut files: Vec<_> = own.iter().chain(&names).cloned().collect();
        files.retain(|name| is_open_file(name));
        files.sort();
        files.dedup();
        paths.extend(files.iter().map(|file| file.to_string_lossy().into_owned()));
        if !FolderWatcher::WATCHES_ONE_FOLDER_ALONE {
            let config = real(&self.config_dir);
            own.retain(|name| {
                !files.contains(name) && !name.parent().is_some_and(|at| config.starts_with(at))
            });
        }
        names.extend(own);
        names.sort();
        names.dedup();
        Watched { paths, names }
    }

    pub(super) fn follow_links(&self, name: &ThemeName, used: &mut UsedWatcher) {
        let next = self.to_watch(name);
        let mut watched = self.watched.lock();
        if *watched == next {
            return;
        }
        *used = self.live_watcher();
        if let Some(watcher) = used {
            watcher.watch_with_names(next.paths.clone(), next.names.clone());
            *watched = next;
            #[cfg(test)]
            self.run_meanwhile(watcher);
        }
    }

    pub fn watch(self: &Arc<Self>) {
        if let Some(unused) = self.install_watcher() {
            unused.stop_by(Instant::now());
        }
    }

    fn install_watcher(self: &Arc<Self>) -> Option<Arc<FolderWatcher>> {
        let _one_at_a_time = self.reconciling.lock();
        if self.stopped() {
            return None;
        }
        let me = Arc::downgrade(self);
        let watcher = Arc::new(FolderWatcher::new(Box::new(move |_| {
            if let Some(me) = me.upgrade() {
                me.reconcile();
                if !me.stopped() {
                    me.tell_folder_changed();
                }
            }
        })));
        let next = self.to_watch(&self.shown_name().unwrap_or(ThemeName::Own));
        watcher.watch_with_names(next.paths.clone(), next.names.clone());
        *self.watched.lock() = next;
        #[cfg(test)]
        self.run_meanwhile(&watcher);
        let mut watch = self.watch.lock();
        if matches!(*watch, Watch::Stopped) {
            return Some(watcher);
        }
        match std::mem::replace(&mut *watch, Watch::Live(watcher)) {
            Watch::Live(replaced) => Some(replaced),
            Watch::Idle | Watch::Stopped => None,
        }
    }

    pub(super) fn stopped(&self) -> bool {
        matches!(*self.watch.lock(), Watch::Stopped)
    }

    pub(super) fn live_watcher(&self) -> Option<Arc<FolderWatcher>> {
        match &*self.watch.lock() {
            Watch::Live(watcher) => Some(Arc::clone(watcher)),
            Watch::Idle | Watch::Stopped => None,
        }
    }

    fn stop_watching(&self) -> UsedWatcher {
        match std::mem::replace(&mut *self.watch.lock(), Watch::Stopped) {
            Watch::Live(watcher) => Some(watcher),
            Watch::Idle | Watch::Stopped => None,
        }
    }

    pub fn stop(&self) {
        if let Some(watcher) = self.stop_watching() {
            watcher.stop_by(Instant::now());
        }
    }

    pub(super) fn stop_for_quit(&self, stops: &mut Stops) {
        if let Some(watcher) = self.stop_watching() {
            let watcher = ManuallyDrop::new(watcher);
            stops.stop_on_a_thread("ardia-theme-unwatch", move || {
                ManuallyDrop::into_inner(watcher).stop()
            });
        }
    }
}

#[cfg(test)]
impl ConfigTheme {
    fn run_meanwhile(&self, watcher: &Arc<FolderWatcher>) {
        let meanwhile = self.meanwhile.lock().take();
        if let Some(meanwhile) = meanwhile {
            meanwhile(watcher);
        }
    }

    pub(crate) fn once_a_watcher_is_used(
        &self,
        run: impl FnOnce(&Arc<FolderWatcher>) + Send + 'static,
    ) {
        *self.meanwhile.lock() = Some(Box::new(run));
    }

    pub(crate) fn watches(&self) -> bool {
        self.live_watcher().is_some()
    }
}

#[cfg(test)]
mod tests;
