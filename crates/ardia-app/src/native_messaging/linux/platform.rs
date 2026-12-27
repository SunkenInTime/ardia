use crate::native_messaging::{HOSTS_DIR, LAUNCH_PROBE, Probe};
use crate::platform::linux_hosts::{linux_config_root, open_private_folder, sync_linux_hosts};
use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

pub(crate) struct TargetDirectory {
    pub(crate) path: PathBuf,
    _dir_fd: std::fs::File,
}

impl TargetDirectory {
    pub(crate) fn open(
        target_dir: &Path,
        hosts: &BTreeMap<String, Vec<u8>>,
        unusable: usize,
    ) -> Result<Self, Probe> {
        use std::os::fd::AsRawFd;
        let dir_fd = open_private_folder(target_dir).map_err(|error| {
            log::warn!("Couldn't open Ardia's native messaging directory: {error}");
            Probe {
                found: hosts.len(),
                missing: hosts.len(),
                unusable,
                ..Probe::default()
            }
        })?;
        Ok(Self {
            path: PathBuf::from(format!("/proc/self/fd/{}", dir_fd.as_raw_fd())),
            _dir_fd: dir_fd,
        })
    }
}

pub struct LinuxHostWatch {
    watcher: Option<Arc<crate::folder_watch::FolderWatcher>>,
    active: Arc<Mutex<bool>>,
}

impl LinuxHostWatch {
    pub(crate) fn stop_by(mut self, deadline: Instant) -> bool {
        let watcher = self.watcher.take();
        let Some(mut active) = self.active.try_lock_until(deadline) else {
            log::warn!("native messaging files are still being written at the end of the quit");
            std::mem::forget(watcher);
            return false;
        };
        *active = false;
        drop(active);
        watcher.is_none_or(|watcher| watcher.stop_by(deadline))
    }
}

impl Drop for LinuxHostWatch {
    fn drop(&mut self) {
        if let Some(watcher) = self.watcher.take() {
            *self.active.lock() = false;
            watcher.stop();
        }
    }
}

pub fn sync_at_launch(user_data_dir: &Path) -> Option<LinuxHostWatch> {
    let root = linux_config_root(|name| std::env::var_os(name))?;
    let paths = ["chromium", "google-chrome"]
        .into_iter()
        .map(|browser| root.join(browser).join(HOSTS_DIR))
        .collect();
    let active = Arc::new(Mutex::new(true));
    let initial = active.lock();
    let watcher = Arc::new(crate::folder_watch::FolderWatcher::new(Box::new({
        let running = active.clone();
        let config_root = root.clone();
        let data_dir = user_data_dir.to_path_buf();
        move |_| {
            let running = running.lock();
            if !*running {
                return;
            }
            sync_linux_hosts(&data_dir, Some(&config_root));
            ardia_telemetry::counts::count("native_messaging_live_resyncs");
        }
    })));
    watcher.watch_paths(paths);
    *LAUNCH_PROBE.lock() = Some(sync_linux_hosts(user_data_dir, Some(&root)));
    drop(initial);
    Some(LinuxHostWatch {
        watcher: Some(watcher),
        active,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn watch() -> (LinuxHostWatch, Arc<Mutex<bool>>) {
        let active = Arc::new(Mutex::new(true));
        let watcher = crate::folder_watch::FolderWatcher::new(Box::new(|_| {}));
        let watch = LinuxHostWatch {
            watcher: Some(Arc::new(watcher)),
            active: Arc::clone(&active),
        };
        (watch, active)
    }

    #[test]
    fn a_quit_out_of_time_leaves_a_running_sync_of_the_hosts_behind() {
        let (watch, active) = watch();
        let syncing = active.lock();
        let (stopped, ended) = std::sync::mpsc::channel();
        std::thread::spawn(move || stopped.send(watch.stop_by(Instant::now())));
        let answer = ended.recv_timeout(Duration::from_secs(20));
        drop(syncing);
        assert_eq!(answer, Ok(false), "the quit waits for the sync");
    }

    #[test]
    fn a_quit_with_time_left_ends_the_sync_of_the_hosts_for_good() {
        let (watch, active) = watch();
        assert!(watch.stop_by(Instant::now() + Duration::from_secs(20)));
        assert!(!*active.lock());
    }
}
