use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use ardia_telemetry::counts;

use super::super::codec::LOCK;
use super::super::durable::Durable;
use super::super::model::{Head, OpenError};
use super::{
    SyncStore, UBIQUITOUS_DIR, now_ms, read_current, read_frames, read_snapshot, store_root,
};

impl SyncStore {
    pub(super) fn unread(data_dir: &Path, fs: Arc<dyn Durable>) -> Result<SyncStore, OpenError> {
        let consent = counts::consent_in_scope();
        if fs.ubiquitous(data_dir) {
            counts::add_for(consent.as_ref(), UBIQUITOUS_DIR, 1);
            return Err(OpenError::Ubiquitous);
        }
        let root = store_root(data_dir);
        fs.create_dir(&root)
            .map_err(|e| OpenError::Io(e.to_string()))?;
        let lock = match fs.lock(&root.join(LOCK)) {
            Ok(lock) => lock,
            Err(problem) if problem.kind() == std::io::ErrorKind::WouldBlock => {
                return Err(OpenError::Busy);
            }
            Err(problem) => return Err(OpenError::Io(problem.to_string())),
        };
        Ok(SyncStore {
            root,
            fs,
            _lock: Some(lock),
            keys: None,
            head: Head::default(),
            initialized: false,
            left_behind: 0,
            last_hash: String::new(),
            snapshot_bytes: 0,
            bytes: 0,
            compacted_at: now_ms(),
            dirty: HashMap::new(),
            owe_seq: 0,
            acks_queued: Vec::new(),
            closed: false,
            pending_read: None,
            recovered: false,
            unsynced: Vec::new(),
            stale_marks: HashSet::new(),
            owed_on_confirm: Vec::new(),
            clear_dirty_on_confirm: None,
            remove_on_confirm: Vec::new(),
            closed_flag: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        })
    }

    pub fn open_past_oversized(
        data_dir: &Path,
        fs: Arc<dyn Durable>,
    ) -> Result<SyncStore, OpenError> {
        let mut store = Self::unread(data_dir, fs.clone())?;
        store.unsynced = vec![data_dir.to_path_buf()];
        let Some(generation) = read_current(fs.as_ref(), &store.root)? else {
            return Ok(store);
        };
        let read = read_snapshot(fs.as_ref(), &store.root, generation)
            .and_then(|snapshot| read_frames(fs.as_ref(), &store.root, &snapshot));
        match read {
            Err(OpenError::Oversized(_)) => {
                store.left_behind = generation;
                Ok(store)
            }
            Err(problem) => Err(problem),
            Ok(_) => Err(OpenError::Busy),
        }
    }
}
