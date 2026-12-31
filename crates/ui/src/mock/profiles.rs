use futures::channel::oneshot;
use state::ProfileId;

use super::MockUiHost;
use crate::host::UiHost as _;
use crate::settings::{DeletedData, DeletedReply};

impl MockUiHost {
    pub(super) fn deleted_by_key(&self, profile: &ProfileId) -> DeletedReply {
        let state = self.store.snapshot();
        let key = state.engine_profile(profile);
        let shared = state
            .profiles
            .keys()
            .any(|other| other != profile && state.engine_profile(other) == key);
        let has_containers = state
            .profiles
            .get(profile)
            .is_some_and(|profile| !profile.containers.is_empty());
        let status = self.sync_status();
        let synced = status.profiles.iter().any(|p| p.profile_id == *profile);
        let deleted = DeletedData::decide(key.is_empty(), shared, has_containers);
        let (answer, reply) = oneshot::channel();
        let _ = answer.send(deleted.when_synced(synced));
        reply
    }
}
