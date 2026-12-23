use std::collections::HashMap;

use crate::tabs::Delta;
use crate::{Store, StoreResult, Tab, check_id};

#[derive(Default)]
pub(crate) struct FetchedTabs {
    tabs: HashMap<String, Tab>,
    deletions: u64,
}

struct ReadTab {
    found: Option<Tab>,
    deletions: u64,
}

impl Store {
    pub fn fetch_archived(&self, id: &str) -> StoreResult<bool> {
        check_id(id)?;
        loop {
            let read = self.read_archived(id)?;
            if let Some(kept) = self.keep_unless_deleted(read) {
                return Ok(kept);
            }
        }
    }

    fn read_archived(&self, id: &str) -> StoreResult<ReadTab> {
        let deletions = self.fetched.lock().deletions;
        let found = self.archived_from_db(id)?;
        Ok(ReadTab { found, deletions })
    }

    fn keep_unless_deleted(&self, read: ReadTab) -> Option<bool> {
        let mut fetched = self.fetched.lock();
        if fetched.deletions != read.deletions {
            return None;
        }
        let kept = read.found.is_some();
        fetched
            .tabs
            .extend(read.found.map(|tab| (tab.id.clone(), tab)));
        Some(kept)
    }

    pub(crate) fn take_fetched(&self, id: &str) -> Option<Tab> {
        self.fetched.lock().tabs.remove(id)
    }

    pub(crate) fn forget_fetched(&self, delta: &Delta) {
        if !delta.clear_archived && delta.remove.is_empty() {
            return;
        }
        let mut fetched = self.fetched.lock();
        if delta.clear_archived {
            fetched.tabs.clear();
        }
        for id in &delta.remove {
            fetched.tabs.remove(id);
        }
        fetched.deletions = fetched.deletions.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::{OpenRequest, TabAction, TabOrigin};

    #[test]
    fn deleting_one_archived_tab_keeps_another_that_was_fetched() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), true, Arc::new(|_| {})).unwrap();
        let archived = |url: &str| {
            let request = OpenRequest::new(url, TabOrigin::Typed);
            let opened = store.apply(TabAction::Open { request }, 1).unwrap();
            let id = opened.opened.unwrap().id;
            let ids = vec![id.clone()];
            let undoable = false;
            store
                .apply(TabAction::Archive { ids, undoable }, 2)
                .unwrap();
            assert!(store.fetch_archived(&id).unwrap());
            id
        };
        let kept = archived("https://kept.example/");
        let deleted = archived("https://deleted.example/");
        let ids = vec![deleted.clone()];
        store.apply(TabAction::DeleteArchived { ids }, 3).unwrap();
        assert!(store.take_fetched(&deleted).is_none());
        let id = kept.clone();
        let selecting = true;
        let restored = store
            .apply(TabAction::RestoreArchived { id, selecting }, 4)
            .unwrap();
        assert_eq!(restored.reopened, vec![kept]);
        store.close().unwrap();
    }

    #[test]
    fn a_tab_deleted_between_the_read_and_the_restore_is_not_kept() {
        for deleting in ["this tab", "the archive", "everything", "nothing"] {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::open(dir.path(), true, Arc::new(|_| {})).unwrap();
            let request = OpenRequest::new("https://kept.example/", TabOrigin::Typed);
            let opened = store.apply(TabAction::Open { request }, 1).unwrap();
            let id = opened.opened.unwrap().id;
            let ids = vec![id.clone()];
            let undoable = false;
            store
                .apply(TabAction::Archive { ids, undoable }, 2)
                .unwrap();

            let read = store.read_archived(&id).unwrap();
            assert!(read.found.is_some());
            let ids = vec![id.clone()];
            let deletion = match deleting {
                "this tab" => Some(TabAction::DeleteArchived { ids }),
                "the archive" => Some(TabAction::ClearArchive),
                "everything" => Some(TabAction::ForgetAll),
                _ => None,
            };
            let deleted = deletion.is_some();
            if let Some(deletion) = deletion {
                store.apply(deletion, 3).unwrap();
            }
            let kept = store.keep_unless_deleted(read);
            assert_eq!(kept, (!deleted).then_some(true), "{deleting}");
            assert_eq!(store.fetch_archived(&id).unwrap(), !deleted, "{deleting}");
            assert_eq!(store.take_fetched(&id).is_some(), !deleted, "{deleting}");
            store.close().unwrap();
        }
    }
}
