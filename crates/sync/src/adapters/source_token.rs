use std::any::Any;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use parking_lot::Mutex;
use state::sync::SyncDoc;
use state::{BrowserState, ProfileId};

use super::AdapterMemory;

const BOOKMARK_SOURCE: &str = "bookmarks_source:";
const HISTORY_SOURCE: &str = "history_source:";
const HISTORY_EXTRACT: &str = "history_extract:";
const HISTORY_UNIONS: &str = "history_unions:";

pub(super) fn bookmark_source_slot(profile: &ProfileId) -> String {
    format!("{BOOKMARK_SOURCE}{}", profile.as_str())
}

pub(super) fn history_source_slot(profile: &ProfileId) -> String {
    format!("{HISTORY_SOURCE}{}", profile.as_str())
}

pub(super) fn history_extract_slot(profile: &ProfileId) -> String {
    format!("{HISTORY_EXTRACT}{}", profile.as_str())
}

pub(super) fn history_unions_slot(profile: &ProfileId) -> String {
    format!("{HISTORY_UNIONS}{}", profile.as_str())
}

static NEXT_SOURCE_TOKEN: AtomicU64 = AtomicU64::new(1);

struct SourceToken<T, K> {
    snapshot: Weak<T>,
    extra: K,
    token: u64,
}

impl AdapterMemory {
    pub(super) fn source_token<T: Any + Send + Sync, K: Any + Send + Eq>(
        &mut self,
        name: &str,
        value: &Arc<T>,
        extra: K,
    ) -> u64 {
        let slot = self.slot::<Option<SourceToken<T, K>>>(name);
        let snapshot = Arc::downgrade(value);
        if let Some(previous) = slot
            && previous.snapshot.ptr_eq(&snapshot)
            && previous.extra == extra
        {
            return previous.token;
        }
        let token = NEXT_SOURCE_TOKEN.fetch_add(1, Ordering::Relaxed);
        *slot = Some(SourceToken {
            snapshot,
            extra,
            token,
        });
        token
    }

    pub(super) fn release_bookmark_snapshots(&mut self, profile: &ProfileId) {
        self.slots.remove(&bookmark_source_slot(profile));
    }

    pub(super) fn release_history_snapshots(&mut self, profile: &ProfileId) {
        self.slots.remove(&history_source_slot(profile));
        self.slots.remove(&history_extract_slot(profile));
        self.slots.remove(&history_unions_slot(profile));
    }

    pub(crate) fn release_profile_snapshots(&mut self, profile: &ProfileId) {
        self.release_bookmark_snapshots(profile);
        self.release_history_snapshots(profile);
    }

    pub(crate) fn release_type_snapshots(&mut self, data_type: &str) {
        match data_type {
            "bookmarks" => self
                .slots
                .retain(|key, _| !key.starts_with(BOOKMARK_SOURCE)),
            "history" => self.slots.retain(|key, _| {
                ![HISTORY_SOURCE, HISTORY_EXTRACT, HISTORY_UNIONS]
                    .into_iter()
                    .any(|prefix| key.starts_with(prefix))
            }),
            _ => {}
        }
    }
}

pub(crate) fn release_deleted_profile_snapshots(
    memory: &Mutex<AdapterMemory>,
    state: &BrowserState,
) {
    let mut guard = None;
    for id in state.sync_retired() {
        let profile = ProfileId::new(id.as_str());
        if !state.profiles.contains_key(&profile) {
            guard
                .get_or_insert_with(|| memory.lock())
                .release_profile_snapshots(&profile);
        }
    }
}

pub(crate) fn release_unlinked_snapshots(memory: &Mutex<AdapterMemory>, doc: &Mutex<SyncDoc>) {
    let linked: std::collections::HashSet<_> = doc
        .lock()
        .profiles
        .iter()
        .filter(|(_, link)| link.enabled)
        .map(|(id, _)| id.clone())
        .collect();
    memory.lock().slots.retain(|key, _| {
        [
            BOOKMARK_SOURCE,
            HISTORY_SOURCE,
            HISTORY_EXTRACT,
            HISTORY_UNIONS,
        ]
        .into_iter()
        .find_map(|prefix| key.strip_prefix(prefix))
        .is_none_or(|id| linked.contains(id))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn only_consecutive_observations_of_the_same_snapshot_and_day_share_a_token() {
        let snapshots = [Arc::new(1), Arc::new(1)];
        let profile = ProfileId::default_profile();
        let key = history_source_slot(&profile);
        for mut steps in 0..6usize.pow(5) {
            let mut memory = AdapterMemory::default();
            let mut seen = HashSet::new();
            let mut previous = None;
            for _ in 0..5 {
                let step = steps % 6;
                steps /= 6;
                match step {
                    4 => memory.clear(),
                    5 => memory.release_history_snapshots(&profile),
                    _ => {
                        let token = memory.source_token(&key, &snapshots[step % 2], step / 2);
                        if let Some((last, last_token)) = previous
                            && last == step
                        {
                            assert_eq!(token, last_token);
                        } else {
                            assert!(seen.insert(token));
                        }
                        previous = Some((step, token));
                        continue;
                    }
                }
                previous = None;
            }
        }
    }

    #[test]
    fn opting_out_forgets_only_tokens_for_the_disabled_type() {
        let profile = ProfileId::default_profile();
        let tree = Arc::new(1);
        let history = Arc::new(2);
        let mut memory = AdapterMemory::default();
        let tokens = |memory: &mut AdapterMemory| {
            (
                memory.source_token(&bookmark_source_slot(&profile), &tree, ()),
                memory.source_token(&history_source_slot(&profile), &history, 1),
            )
        };
        let before = tokens(&mut memory);
        memory.release_type_snapshots("bookmarks");
        let after = tokens(&mut memory);
        assert_ne!(before.0, after.0);
        assert_eq!(before.1, after.1);
        memory.release_type_snapshots("history");
        let last = tokens(&mut memory);
        assert_eq!(after.0, last.0);
        assert_ne!(after.1, last.1);
    }

    type Release = fn(&Mutex<AdapterMemory>, &ProfileId);

    #[test]
    fn releasing_history_forgets_every_history_slot() {
        let profile = ProfileId::default_profile();
        let bookmarks = bookmark_source_slot(&profile);
        let releases: [(&str, Release); 3] = [
            ("profile", |memory, profile| {
                memory.lock().release_history_snapshots(profile);
            }),
            ("type", |memory, _| {
                memory.lock().release_type_snapshots("history");
            }),
            ("unlinked", |memory, _| {
                release_unlinked_snapshots(memory, &Mutex::new(SyncDoc::default()));
            }),
        ];
        for (name, release) in releases {
            let memory = Mutex::new(AdapterMemory::default());
            for key in [
                bookmarks.clone(),
                history_source_slot(&profile),
                history_extract_slot(&profile),
                history_unions_slot(&profile),
            ] {
                memory.lock().slot::<u8>(&key);
            }
            release(&memory, &profile);
            let left: Vec<String> = memory.lock().slots.keys().cloned().collect();
            let kept = (name != "unlinked").then(|| bookmarks.clone());
            assert_eq!(left, Vec::from_iter(kept), "{name}");
        }
    }

    #[test]
    fn source_tokens_do_not_keep_browsing_data_alive() {
        let mut memory = AdapterMemory::default();
        let value = Arc::new(String::from("page"));
        let weak = Arc::downgrade(&value);
        let token = memory.source_token("slot", &value, ());
        drop(value);
        assert!(weak.upgrade().is_none());
        let next = Arc::new(String::from("page"));
        assert_ne!(memory.source_token("slot", &next, ()), token);
    }
}
