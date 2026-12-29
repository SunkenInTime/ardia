pub mod codec;
pub mod durable;
pub mod effects;
pub mod fold;
pub mod invariants;
pub mod migrate;
pub mod model;
pub mod writer;

#[cfg(test)]
pub mod harness;
#[cfg(test)]
mod writer_tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

pub use durable::{Durable, RealFs, write_atomic};
pub use effects::{EffectOutcome, Outside};
pub use model::{
    CommitError, Effect, EffectId, Entry, Generation, Head, HeadId, Listed, OpenError, Owed,
    Scopes, SetupId, Sgen, Txn, new_setup, new_sgen,
};
pub use writer::{SyncStore, read_head_doc, store_root};

pub type StoreHandle = Arc<parking_lot::Mutex<SyncStore>>;

type Registered = (
    Weak<parking_lot::Mutex<SyncStore>>,
    Arc<std::sync::atomic::AtomicBool>,
);

type Registry = HashMap<PathBuf, Registered>;

static OPEN: parking_lot::Mutex<Option<Registry>> = parking_lot::Mutex::new(None);

fn registry_key(data_dir: &Path) -> PathBuf {
    std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf())
}

pub fn shared(data_dir: &Path, fs: Arc<dyn Durable>) -> Result<StoreHandle, OpenError> {
    let key = registry_key(data_dir);
    let mut open = OPEN.lock();
    let registry = open.get_or_insert_with(HashMap::new);
    registry.retain(|_, (store, _)| store.strong_count() > 0);
    if let Some((store, closed)) = registry.get(&key)
        && !closed.load(std::sync::atomic::Ordering::Acquire)
        && let Some(store) = store.upgrade()
    {
        return Ok(store);
    }
    let store = SyncStore::open(data_dir, fs)?;
    let closed = store.closed_flag();
    let store = Arc::new(parking_lot::Mutex::new(store));
    registry.insert(key, (Arc::downgrade(&store), closed));
    Ok(store)
}

pub fn share_recovered(data_dir: &Path, store: &StoreHandle) {
    let key = registry_key(data_dir);
    let closed = store.lock().closed_flag();
    let mut open = OPEN.lock();
    if !closed.load(std::sync::atomic::Ordering::Acquire) {
        open.get_or_insert_with(HashMap::new)
            .insert(key, (Arc::downgrade(store), closed));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_process_shares_one_store_per_data_dir_and_a_closed_one_keeps_refusing_its_holders() {
        let dir = tempfile::tempdir().unwrap();
        let first = shared(dir.path(), Arc::new(RealFs)).unwrap();
        let second = shared(dir.path(), Arc::new(RealFs)).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        first.lock().close();
        let reopened = shared(dir.path(), Arc::new(RealFs)).unwrap();
        assert!(!Arc::ptr_eq(&first, &reopened));
        assert!(!reopened.lock().closed());
        let base = second.lock().head().id;
        assert_eq!(
            second.lock().commit(base, Txn::default()),
            Err(CommitError::Closed)
        );
    }

    #[test]
    fn a_recovered_store_closed_before_it_was_shared_never_replaces_the_one_open_now() {
        let dir = tempfile::tempdir().unwrap();
        let recovered = SyncStore::open_past_oversized(dir.path(), Arc::new(RealFs)).unwrap();
        let recovered = Arc::new(parking_lot::Mutex::new(recovered));
        recovered.lock().close();
        let open_now = shared(dir.path(), Arc::new(RealFs)).unwrap();
        share_recovered(dir.path(), &recovered);
        let joined = shared(dir.path(), Arc::new(RealFs)).unwrap();
        assert!(Arc::ptr_eq(&joined, &open_now));
    }
}
