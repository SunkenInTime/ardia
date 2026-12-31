use std::sync::Arc;

use serde_json::Value;

use super::Tx;
use super::changes::Topics;
use crate::ids::ProfileId;
use crate::state::BrowserState;

const SYNC_MARK: &str = "syncMark";
const SYNC_RETIRED: &str = "syncRetired";
const SYNC_DELETED: &str = "syncDeleted";

impl BrowserState {
    pub fn sync_mark(&self) -> &str {
        self.persisted
            .extra
            .get(SYNC_MARK)
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    pub fn sync_retired(&self) -> Vec<String> {
        self.sync_list(SYNC_RETIRED)
    }

    pub fn sync_deleted(&self) -> Vec<String> {
        self.sync_list(SYNC_DELETED)
    }

    fn sync_list(&self, name: &str) -> Vec<String> {
        self.persisted
            .extra
            .get(name)
            .and_then(Value::as_array)
            .map(|ids| {
                ids.iter()
                    .filter_map(|id| id.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    }
}

impl Tx<'_> {
    pub(super) fn set_sync_mark(&mut self, mark: String) {
        if self.s.sync_mark() == mark {
            return;
        }
        Arc::make_mut(&mut self.s.persisted)
            .extra
            .insert(SYNC_MARK.to_owned(), Value::String(mark));
        self.out.changes.note(Topics::BOOKKEEPING, false);
    }

    fn put_sync_list(&mut self, name: &str, ids: Vec<String>) {
        let extra = &mut Arc::make_mut(&mut self.s.persisted).extra;
        if ids.is_empty() {
            extra.shift_remove(name);
        } else {
            extra.insert(
                name.to_owned(),
                Value::Array(ids.into_iter().map(Value::String).collect()),
            );
        }
        self.out.changes.note(Topics::BOOKKEEPING, false);
    }

    pub(super) fn note_sync_retired(&mut self, profile: &ProfileId) {
        if profile.is_incognito() {
            return;
        }
        let mut ids = self.s.sync_retired();
        ids.retain(|id| id != profile.as_str());
        ids.push(profile.as_str().to_owned());
        self.put_sync_list(SYNC_RETIRED, ids);
    }

    pub(super) fn set_sync_deleted(&mut self, profile: &ProfileId, deleted: bool) {
        let mut ids = self.s.sync_deleted();
        if ids.iter().any(|id| id == profile.as_str()) == deleted {
            return;
        }
        ids.retain(|id| id != profile.as_str());
        ids.extend(deleted.then(|| profile.to_string()));
        self.put_sync_list(SYNC_DELETED, ids);
    }

    pub(super) fn forget_sync_retired(&mut self, profiles: &[String]) {
        let ids = self.s.sync_retired();
        let left: Vec<String> = ids
            .iter()
            .filter(|id| !profiles.contains(id))
            .cloned()
            .collect();
        if left.len() != ids.len() {
            self.put_sync_list(SYNC_RETIRED, left);
        }
    }
}
