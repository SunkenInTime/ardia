use std::collections::HashMap;

use crate::tabs::Delta;
use crate::{Store, StoreResult, Tab, check_id};

#[derive(Default)]
pub(crate) struct FetchedTabs {
    tabs: HashMap<String, Tab>,
    changes: u64,
}

struct ReadTab {
    found: Option<Tab>,
    changes: u64,
}

impl Store {
    pub fn fetch_archived(&self, id: &str) -> StoreResult<bool> {
        check_id(id)?;
        loop {
            let read = self.read_archived(id)?;
            if let Some(kept) = self.keep_unless_changed(read) {
                return Ok(kept);
            }
        }
    }

    fn read_archived(&self, id: &str) -> StoreResult<ReadTab> {
        let changes = self.fetched.lock().changes;
        let found = self.archived_from_db(id)?;
        Ok(ReadTab { found, changes })
    }

    fn keep_unless_changed(&self, read: ReadTab) -> Option<bool> {
        let mut fetched = self.fetched.lock();
        if fetched.changes != read.changes {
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
        let closed = delta.put.iter().filter(|tab| tab.archived_at_ms.is_some());
        let gone: Vec<&String> = delta
            .remove
            .iter()
            .chain(closed.map(|tab| &tab.id))
            .collect();
        if !delta.clear_archived && gone.is_empty() {
            return;
        }
        let mut fetched = self.fetched.lock();
        if delta.clear_archived {
            fetched.tabs.clear();
        }
        for id in gone {
            fetched.tabs.remove(id);
        }
        fetched.changes = fetched.changes.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::{OpenRequest, TabAction, TabOrigin, TabPatch};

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
    fn a_tab_closed_again_after_the_read_comes_back_as_it_was_last() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), true, Arc::new(|_| {})).unwrap();
        for clear_space in [false, true] {
            let request = OpenRequest {
                space_id: Some("work".to_owned()),
                ..OpenRequest::new("https://older.example/", TabOrigin::Typed)
            };
            let opened = store.apply(TabAction::Open { request }, 1).unwrap();
            let id = opened.opened.unwrap().id;
            store.apply(TabAction::Close { id: id.clone() }, 2).unwrap();
            let read = store.read_archived(&id).unwrap();
            assert!(store.fetch_archived(&id).unwrap());

            store.apply(TabAction::ReopenLastClosed, 3).unwrap();
            let patch = TabPatch {
                url: Some("https://newer.example/".to_owned()),
                ..TabPatch::default()
            };
            let update = TabAction::Update {
                id: id.clone(),
                patch,
            };
            store.apply(update, 4).unwrap();
            if clear_space {
                store
                    .clear_deleted_space("work", None, "first", Some("home"), 5)
                    .unwrap();
            } else {
                store.apply(TabAction::Close { id: id.clone() }, 5).unwrap();
            }

            assert!(store.take_fetched(&id).is_none());
            assert_eq!(store.keep_unless_changed(read), None);
            assert!(store.fetch_archived(&id).unwrap());
            let newest = store.take_fetched(&id).unwrap();
            assert_eq!(newest.url, "https://newer.example/");
        }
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
            let kept = store.keep_unless_changed(read);
            assert_eq!(kept, (!deleted).then_some(true), "{deleting}");
            assert_eq!(store.fetch_archived(&id).unwrap(), !deleted, "{deleting}");
            assert_eq!(store.take_fetched(&id).is_some(), !deleted, "{deleting}");
            store.close().unwrap();
        }
    }
}
